//! What albums and playlists have in common: an id, a web page and tracks.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;

use crate::library::ArtistRef;
use crate::track::{Track, WireTrack};
use crate::wire::{
    WireArtist, WireCover, WireOwner, artist_refs, id_as_number, id_as_string, join_artist_names,
    non_blank,
};

const WEB_URL: &str = "https://music.yandex.ru";

/// Identifies a playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlaylistId {
    /// The owner's account id.
    pub owner_uid: u64,
    /// The playlist's number, unique only within that owner's account. The service
    /// calls it `kind`.
    pub kind: u64,
}

impl PlaylistId {
    /// Read `"1000000001:3"`, which is how the service writes a playlist's id.
    fn parse(text: &str) -> Option<Self> {
        let (owner_uid, kind) = text.split_once(':')?;

        Some(Self {
            owner_uid: owner_uid.parse().ok()?,
            kind: kind.parse().ok()?,
        })
    }
}

/// `{owner_uid}:{kind}`, as the service writes it.
impl fmt::Display for PlaylistId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.owner_uid, self.kind)
    }
}

/// Identifies an album or a playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TracklistId {
    /// An album, by its id.
    Album(u64),
    /// A playlist.
    Playlist(PlaylistId),
}

impl TracklistId {
    /// Read the service's `(context, contextItem)` pair. `None` for other kinds, such
    /// as artists, and for an id that does not parse.
    pub(crate) fn from_context(context: &str, item: &str) -> Option<Self> {
        match context.trim() {
            "album" => item.trim().parse().ok().map(Self::Album),
            "playlist" => PlaylistId::parse(item.trim()).map(Self::Playlist),
            _ => None,
        }
    }

    /// The public web page.
    #[must_use]
    pub fn web_url(self) -> String {
        match self {
            Self::Album(id) => format!("{WEB_URL}/album/{id}"),
            Self::Playlist(PlaylistId { owner_uid, kind }) => {
                format!("{WEB_URL}/users/{owner_uid}/playlists/{kind}")
            }
        }
    }
}

/// `album:{id}` or `playlist:{owner_uid}:{kind}`. Unique, so it can serve as a key.
impl fmt::Display for TracklistId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Album(id) => write!(f, "album:{id}"),
            Self::Playlist(id) => write!(f, "playlist:{id}"),
        }
    }
}

impl From<PlaylistId> for TracklistId {
    fn from(id: PlaylistId) -> Self {
        Self::Playlist(id)
    }
}

/// The public web page of an account's liked tracks. `None` when the login is blank.
#[must_use]
pub fn liked_tracks_url(login: &str) -> Option<String> {
    let login = non_blank(Some(login))?;

    Some(format!("{WEB_URL}/users/{login}/playlists/3"))
}

/// An album or a playlist with its tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracklist {
    /// Identifies the album or playlist.
    pub id: TracklistId,
    /// The title. Empty when the service named none.
    pub title: String,
    /// A playlist's owner, or an album's artists.
    pub subtitle: Option<String>,
    /// An album's artists one by one, with their ids. Empty for a playlist.
    pub artist_refs: Vec<ArtistRef>,
    /// The description, when there is one.
    pub description: Option<String>,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
    /// The count the service states. It can differ from `tracks.len()`, because
    /// tracks that cannot be read are skipped.
    pub track_count: Option<u64>,
    /// The total playing time, when known.
    pub total_duration: Option<Duration>,
    /// How many listeners liked it, when the service said.
    pub likes_count: Option<u64>,
    /// The release year. Albums only.
    pub year: Option<u32>,
    /// The tracks, in order.
    pub tracks: Vec<Track>,
}

/// A `users/{uid}/playlists/{kind}` response.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PlaylistWithTracks {
    title: Option<String>,
    description: Option<String>,
    owner: Option<WireOwner>,
    cover: Option<WireCover>,
    track_count: Option<u64>,
    duration_ms: Option<u64>,
    likes_count: Option<u64>,
    revision: Option<u64>,
    tracks: Vec<PlaylistItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistItem {
    #[serde(default, deserialize_with = "id_as_string")]
    id: Option<String>,
    #[serde(default, deserialize_with = "id_as_number")]
    album_id: Option<u64>,
    track: Option<WireTrack>,
}

/// A track's place in a playlist, as an edit names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistEntry {
    pub(crate) track_id: String,
    pub(crate) album_id: Option<u64>,
}

impl PlaylistEntry {
    /// How an edit spells the entry.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        match self.album_id {
            Some(album_id) => {
                serde_json::json!({ "id": self.track_id, "albumId": album_id.to_string() })
            }
            None => serde_json::json!({ "id": self.track_id }),
        }
    }
}

/// What an edit to a playlist has to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistState {
    pub(crate) revision: u64,
    /// Every entry in order, including unreadable tracks, so positions match the
    /// service's.
    pub(crate) entries: Vec<Option<PlaylistEntry>>,
}

/// An `albums/{id}/with-tracks` response.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct AlbumWithTracks {
    title: Option<String>,
    cover_uri: Option<String>,
    artists: Vec<WireArtist>,
    track_count: Option<u64>,
    likes_count: Option<u64>,
    year: Option<u32>,
    /// One list per disc.
    volumes: Vec<Vec<WireTrack>>,
}

impl PlaylistWithTracks {
    /// `None` when the service sent no revision.
    pub(crate) fn state(&self) -> Option<PlaylistState> {
        Some(PlaylistState {
            revision: self.revision?,
            entries: self
                .tracks
                .iter()
                .map(|item| {
                    let track = item.track.as_ref().and_then(WireTrack::to_track);
                    let track_id = item
                        .id
                        .clone()
                        .or_else(|| track.as_ref().map(|track| track.id.clone()))?;
                    let album_id = item
                        .album_id
                        .or_else(|| track.as_ref().and_then(|track| track.album_id));

                    Some(PlaylistEntry { track_id, album_id })
                })
                .collect(),
        })
    }

    pub(crate) fn into_tracklist(self, id: PlaylistId) -> Tracklist {
        Tracklist {
            id: id.into(),
            title: non_blank(self.title.as_deref()).unwrap_or_default(),
            subtitle: self.owner.as_ref().and_then(WireOwner::best_name),
            artist_refs: Vec::new(),
            description: non_blank(self.description.as_deref()),
            cover_uri: self.cover.as_ref().and_then(WireCover::first_uri),
            track_count: self.track_count,
            total_duration: self.duration_ms.map(Duration::from_millis),
            likes_count: self.likes_count,
            year: None,
            tracks: self
                .tracks
                .iter()
                .filter_map(|item| item.track.as_ref()?.to_titled_track())
                .collect(),
        }
    }
}

impl AlbumWithTracks {
    pub(crate) fn into_tracklist(self, id: u64) -> Tracklist {
        let tracks: Vec<Track> = self
            .volumes
            .iter()
            .flatten()
            .filter_map(WireTrack::to_titled_track)
            .collect();

        Tracklist {
            id: TracklistId::Album(id),
            title: non_blank(self.title.as_deref()).unwrap_or_default(),
            subtitle: join_artist_names(&self.artists),
            artist_refs: artist_refs(&self.artists),
            description: None,
            cover_uri: non_blank(self.cover_uri.as_deref()),
            track_count: self.track_count,
            total_duration: total_duration(&tracks),
            likes_count: self.likes_count,
            year: self.year,
            tracks,
        }
    }
}

/// The sum of the tracks' lengths. A partial sum would be wrong, so this is `None`
/// unless every track has a length.
fn total_duration(tracks: &[Track]) -> Option<Duration> {
    if tracks.is_empty() {
        return None;
    }

    tracks.iter().map(|track| track.duration).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Envelope;

    const PLAYLIST: PlaylistId = PlaylistId {
        owner_uid: 692_529_388,
        kind: 1_042,
    };

    #[test]
    fn the_two_ids_the_service_writes_are_parsed() {
        assert_eq!(
            TracklistId::from_context("album", "43481949"),
            Some(TracklistId::Album(43_481_949))
        );
        assert_eq!(
            TracklistId::from_context("playlist", "692529388:1042"),
            Some(TracklistId::Playlist(PLAYLIST))
        );
    }

    #[test]
    fn an_id_that_will_not_parse_is_no_id() {
        for (context, item) in [
            ("artist", "4155092"),
            ("radio", "user:onyourwave"),
            ("album", "not-a-number"),
            ("album", ""),
            ("playlist", "1000000001"),
            ("playlist", "1000000001:"),
            ("playlist", ":3"),
            ("playlist", "abc:3"),
        ] {
            assert_eq!(
                TracklistId::from_context(context, item),
                None,
                "{context}/{item} must not parse"
            );
        }
    }

    #[test]
    fn displayed_ids_do_not_collide_across_kinds() {
        assert_eq!(TracklistId::Album(3).to_string(), "album:3");
        assert_eq!(
            TracklistId::from(PLAYLIST).to_string(),
            "playlist:692529388:1042"
        );
    }

    #[test]
    fn web_urls_point_at_the_album_or_at_the_owners_playlist() {
        assert_eq!(
            TracklistId::Album(9_018_708).web_url(),
            "https://music.yandex.ru/album/9018708"
        );
        assert_eq!(
            TracklistId::Playlist(PLAYLIST).web_url(),
            "https://music.yandex.ru/users/692529388/playlists/1042"
        );
    }

    #[test]
    fn a_login_gives_the_liked_tracks_page() {
        assert_eq!(
            liked_tracks_url("  ada\n").as_deref(),
            Some("https://music.yandex.ru/users/ada/playlists/3")
        );
        assert_eq!(liked_tracks_url(""), None);
        assert_eq!(liked_tracks_url("   \t "), None);
    }

    #[test]
    fn the_captured_playlist_quotes_the_service_track_count() {
        let body = include_str!("../fixtures/playlist_detail.json");
        let tracklist = serde_json::from_str::<Envelope<PlaylistWithTracks>>(body)
            .expect("the fixture is readable")
            .into_result("the playlist")
            .expect("no error in the envelope")
            .into_tracklist(PLAYLIST);

        assert_eq!(tracklist.id, TracklistId::Playlist(PLAYLIST));
        // The fixture holds three tracks under a `trackCount` of 162.
        assert_eq!(tracklist.track_count, Some(162));
        assert_eq!(tracklist.tracks.len(), 3);
        assert_eq!(tracklist.tracks[0].id, "364729");
        for track in &tracklist.tracks {
            assert!(track.artist_refs.iter().all(|artist| artist.id.is_some()));
            assert!(!track.artist_refs.is_empty());
            assert!(track.album_title.is_some());
        }
    }

    #[test]
    fn the_captured_album_has_tracks() {
        let body = include_str!("../fixtures/album_with_tracks.json");
        let tracklist = serde_json::from_str::<Envelope<AlbumWithTracks>>(body)
            .expect("the fixture is readable")
            .into_result("the album")
            .expect("no error in the envelope")
            .into_tracklist(43_481_949);

        assert_eq!(tracklist.id, TracklistId::Album(43_481_949));
        assert!(!tracklist.tracks.is_empty());
        assert!(!tracklist.artist_refs.is_empty());
        assert!(
            tracklist
                .artist_refs
                .iter()
                .all(|artist| artist.id.is_some())
        );
    }

    #[test]
    fn an_album_has_a_total_only_when_every_track_has_a_length() {
        let total = |volumes: &str| {
            serde_json::from_str::<AlbumWithTracks>(&format!(r#"{{"volumes":{volumes}}}"#))
                .expect("a readable album")
                .into_tracklist(1)
                .total_duration
        };

        assert_eq!(
            total(
                r#"[[{"id":1,"title":"a","durationMs":1000}],[{"id":2,"title":"b","durationMs":500}]]"#
            ),
            Some(Duration::from_millis(1500))
        );
        assert_eq!(
            total(r#"[[{"id":1,"title":"a","durationMs":1000},{"id":2,"title":"b"}]]"#),
            None
        );
        assert_eq!(total("[]"), None);
    }
}
