//! What the account's library holds: artists, albums, playlists, and the likes.

use std::cmp::Reverse;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::tracklist::PlaylistId;
use crate::wire::{
    WireArtist, WireCover, WireOwner, artist_refs, id_as_number, join_artist_names, non_blank,
};

/// What the account likes, as ids.
///
/// Liked tracks are not listed here: see [`crate::Client::liked_track_ids`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LikesSnapshot {
    /// Liked artists, newest like first.
    pub artist_ids: Vec<u64>,
    /// Liked albums, newest like first.
    pub album_ids: Vec<u64>,
    /// Liked playlists, newest like first. [`crate::Client::playlists`] has the
    /// metadata.
    pub playlist_ids: Vec<PlaylistId>,
    /// When the account last liked a track, or `None` when it never has.
    pub last_track_liked_at: Option<DateTime<Utc>>,
}

impl LikesSnapshot {
    /// The service does not sort its answer, so each section is sorted here.
    pub(crate) fn from_wire(collection: Collection) -> Self {
        let mut artists = liked_items(collection.liked_artists);
        artists.sort_by_key(|liked| Reverse(liked.timestamp));

        let mut albums = liked_items(collection.liked_albums);
        albums.sort_by_key(|liked| Reverse(liked.timestamp));

        let mut playlists = liked_items(collection.liked_playlists);
        playlists.sort_by_key(|liked| Reverse(liked.composite_data.timestamp));

        Self {
            artist_ids: artists.iter().map(|liked| liked.artist_id).collect(),
            album_ids: albums.iter().map(|liked| liked.album_id).collect(),
            playlist_ids: playlists
                .iter()
                .map(|liked| PlaylistId {
                    owner_uid: liked.composite_data.uid,
                    kind: liked.composite_data.kind,
                })
                .collect(),
            last_track_liked_at: liked_items(collection.liked_tracks)
                .iter()
                .map(|liked| liked.timestamp)
                .max(),
        }
    }
}

/// A `collection/sync` response.
#[derive(Debug, Deserialize)]
pub(crate) struct CollectionResult {
    pub(crate) values: Collection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "the fields are named as the service names them"
)]
pub(crate) struct Collection {
    liked_artists: Option<Section<LikedArtist>>,
    liked_albums: Option<Section<LikedAlbum>>,
    liked_playlists: Option<Section<LikedPlaylist>>,
    liked_tracks: Option<Section<LikedTrack>>,
}

#[derive(Debug, Deserialize)]
struct Section<T> {
    values: Liked<T>,
}

#[derive(Debug, Deserialize)]
struct Liked<T> {
    liked: Vec<T>,
}

fn liked_items<T>(section: Option<Section<T>>) -> Vec<T> {
    section.map_or_else(Vec::new, |section| section.values.liked)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LikedArtist {
    artist_id: u64,
    timestamp: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LikedAlbum {
    album_id: u64,
    timestamp: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LikedPlaylist {
    composite_data: LikedPlaylistData,
}

#[derive(Debug, Deserialize)]
struct LikedPlaylistData {
    uid: u64,
    kind: u64,
    timestamp: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct LikedTrack {
    timestamp: DateTime<Utc>,
}

/// An artist as a track or an album credits them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRef {
    /// The artist's id. `None` when the artist has no page, as for some uploaded
    /// tracks.
    pub id: Option<u64>,
    /// The artist's name.
    pub name: String,
}

/// An artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artist {
    /// The artist's id.
    pub id: u64,
    /// The artist's name.
    pub name: String,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
}

/// An artist as `artists` and most other answers send it.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireArtistDetail {
    #[serde(default, deserialize_with = "id_as_number")]
    id: Option<u64>,
    name: Option<String>,
    cover: Option<WireCover>,
    pub(crate) genres: Vec<String>,
    pub(crate) likes_count: Option<u64>,
    pub(crate) description: Option<WireDescription>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireDescription {
    pub(crate) text: Option<String>,
}

impl Artist {
    /// `None` when the id or the name is missing.
    pub(crate) fn from_wire(artist: &WireArtistDetail) -> Option<Self> {
        Some(Self {
            id: artist.id?,
            name: non_blank(artist.name.as_deref())?,
            cover_uri: artist.cover.as_ref().and_then(WireCover::first_uri),
        })
    }
}

/// An album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    /// The album's id.
    pub id: u64,
    /// The album's title.
    pub title: String,
    /// The artists' names, joined with commas. Empty when the service named none.
    pub artists: String,
    /// The same artists one by one, with their ids.
    pub artist_refs: Vec<ArtistRef>,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireAlbum {
    #[serde(deserialize_with = "id_as_number")]
    id: Option<u64>,
    title: Option<String>,
    /// A plain path, not the object a playlist sends.
    cover_uri: Option<String>,
    artists: Vec<WireArtist>,
}

impl Album {
    /// `None` when the id or the title is missing.
    pub(crate) fn from_wire(album: &WireAlbum) -> Option<Self> {
        Some(Self {
            id: album.id?,
            title: non_blank(album.title.as_deref())?,
            artists: join_artist_names(&album.artists).unwrap_or_default(),
            artist_refs: artist_refs(&album.artists),
            cover_uri: non_blank(album.cover_uri.as_deref()),
        })
    }
}

/// A playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// Identifies the playlist.
    pub id: PlaylistId,
    /// The playlist's title.
    pub title: String,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
    /// The owner's name, or their login when they have no name.
    pub owner_name: Option<String>,
    /// The track count, when the service stated one.
    pub track_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePlaylist {
    uid: Option<u64>,
    kind: Option<u64>,
    title: Option<String>,
    track_count: Option<u64>,
    cover: Option<WireCover>,
    owner: Option<WireOwner>,
    pub(crate) revision: Option<u64>,
}

impl Playlist {
    /// `None` when the owner, the kind or the title is missing.
    pub(crate) fn from_wire(playlist: &WirePlaylist) -> Option<Self> {
        Some(Self {
            id: PlaylistId {
                owner_uid: playlist.uid?,
                kind: playlist.kind?,
            },
            title: non_blank(playlist.title.as_deref())?,
            cover_uri: playlist.cover.as_ref().and_then(WireCover::first_uri),
            owner_name: playlist.owner.as_ref().and_then(WireOwner::best_name),
            track_count: playlist.track_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Envelope;

    const LIVE_SYNC: &str = include_str!("../fixtures/collection_sync.json");
    const LIVE_ARTIST: &str = include_str!("../fixtures/artist.json");
    const LIVE_ALBUMS: &str = include_str!("../fixtures/albums.json");
    const LIVE_PLAYLISTS: &str = include_str!("../fixtures/own_playlists.json");
    /// From another user's `users/{uid}/playlists?kinds=`.
    const LIVE_LIKED_PLAYLISTS: &str = include_str!("../fixtures/liked_playlists.json");

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().expect("a fixed timestamp parses")
    }

    fn section<T>(liked: Vec<T>) -> Section<T> {
        Section {
            values: Liked { liked },
        }
    }

    fn collection(
        artists: Vec<(u64, &str)>,
        albums: Vec<(u64, &str)>,
        playlists: Vec<(u64, u64, &str)>,
        tracks: Vec<&str>,
    ) -> Collection {
        Collection {
            liked_artists: Some(section(
                artists
                    .into_iter()
                    .map(|(artist_id, timestamp)| LikedArtist {
                        artist_id,
                        timestamp: at(timestamp),
                    })
                    .collect(),
            )),
            liked_albums: Some(section(
                albums
                    .into_iter()
                    .map(|(album_id, timestamp)| LikedAlbum {
                        album_id,
                        timestamp: at(timestamp),
                    })
                    .collect(),
            )),
            liked_playlists: Some(section(
                playlists
                    .into_iter()
                    .map(|(uid, kind, timestamp)| LikedPlaylist {
                        composite_data: LikedPlaylistData {
                            uid,
                            kind,
                            timestamp: at(timestamp),
                        },
                    })
                    .collect(),
            )),
            liked_tracks: Some(section(
                tracks
                    .into_iter()
                    .map(|timestamp| LikedTrack {
                        timestamp: at(timestamp),
                    })
                    .collect(),
            )),
        }
    }

    #[test]
    fn every_section_is_ordered_newest_first() {
        let snapshot = LikesSnapshot::from_wire(collection(
            vec![
                (1, "2024-08-06T17:55:24Z"),
                (2, "2026-01-02T00:00:00Z"),
                (3, "2025-06-01T00:00:00Z"),
            ],
            vec![(10, "2025-02-04T06:53:29Z"), (11, "2026-02-04T06:53:29Z")],
            vec![
                (1_000_000_001, 1007, "2025-03-28T09:17:51Z"),
                (2_287_949_645, 1_148_841, "2025-12-01T08:01:58Z"),
            ],
            vec![],
        ));

        assert_eq!(snapshot.artist_ids, vec![2, 3, 1]);
        assert_eq!(snapshot.album_ids, vec![11, 10]);
        assert_eq!(
            snapshot.playlist_ids,
            vec![
                PlaylistId {
                    owner_uid: 2_287_949_645,
                    kind: 1_148_841
                },
                PlaylistId {
                    owner_uid: 1_000_000_001,
                    kind: 1007
                },
            ]
        );
    }

    #[test]
    fn the_liked_tracks_timestamp_is_the_newest_like() {
        let snapshot = LikesSnapshot::from_wire(collection(
            vec![],
            vec![],
            vec![],
            vec![
                "2026-08-29T10:26:34Z",
                "2026-08-31T11:10:33Z",
                "2026-08-30T13:53:13Z",
            ],
        ));

        assert_eq!(
            snapshot.last_track_liked_at,
            Some(at("2026-08-31T11:10:33Z"))
        );
    }

    #[test]
    fn an_empty_liked_tracks_section_states_no_date() {
        let snapshot = LikesSnapshot::from_wire(collection(vec![], vec![], vec![], vec![]));

        assert_eq!(snapshot.last_track_liked_at, None);
    }

    #[test]
    fn an_absent_section_is_an_empty_list() {
        let snapshot = LikesSnapshot::from_wire(Collection::default());

        assert_eq!(snapshot, LikesSnapshot::default());
    }

    #[test]
    fn the_captured_sync_reduces_to_a_snapshot() {
        let mut body: serde_json::Value =
            serde_json::from_str(LIVE_SYNC).expect("the fixture is JSON");
        let collection: Collection = serde_json::from_value(body["result"]["values"].take())
            .expect("the captured answer is readable");

        let snapshot = LikesSnapshot::from_wire(collection);

        assert_eq!(snapshot.artist_ids.len(), 4);
        assert_eq!(snapshot.album_ids.len(), 4);
        assert_eq!(snapshot.playlist_ids.len(), 2);
        assert_eq!(
            snapshot.last_track_liked_at,
            Some(at("2026-08-31T11:10:33Z"))
        );
    }

    #[test]
    fn an_artist_the_service_does_not_know_is_left_out() {
        let body = r#"[{"id":"99999999","error":"not-found"},{"id":3,"name":"Каста"}]"#;
        let answered: Vec<WireArtistDetail> = serde_json::from_str(body).expect("decodes");

        let found: Vec<_> = answered.iter().filter_map(Artist::from_wire).collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, 3);
    }

    #[test]
    fn the_captured_artist_is_readable() {
        let mut body: serde_json::Value =
            serde_json::from_str(LIVE_ARTIST).expect("the fixture is JSON");
        let artist: WireArtistDetail = serde_json::from_value(body["result"]["artist"].take())
            .expect("the captured answer is readable");

        let summary = Artist::from_wire(&artist).expect("a readable artist");

        assert_eq!(summary.id, 5_466_847);
        assert_eq!(summary.name, "NBSPLV");
        assert!(
            summary
                .cover_uri
                .as_deref()
                .is_some_and(|uri| uri.contains("%%")),
            "the cover path is carried unresolved, template and all"
        );
    }

    #[test]
    fn an_artist_with_no_name_is_skipped() {
        let mut artist = WireArtistDetail {
            id: Some(42),
            name: Some("  ".to_string()),
            cover: None,
            ..WireArtistDetail::default()
        };

        assert_eq!(Artist::from_wire(&artist), None);

        artist.name = Some("NBSPLV".to_string());
        artist.id = None;
        assert_eq!(Artist::from_wire(&artist), None);
    }

    /// One of the three entries is a real `not-found` answer.
    #[test]
    fn a_batch_carrying_an_unreadable_album_still_yields_the_others() {
        let mut body: serde_json::Value =
            serde_json::from_str(LIVE_ALBUMS).expect("the fixture is JSON");
        let albums: Vec<WireAlbum> =
            serde_json::from_value(body["result"].take()).expect("the captured answer is readable");

        assert_eq!(albums.len(), 3, "the fixture answers for three ids");

        let summaries: Vec<_> = albums.iter().filter_map(Album::from_wire).collect();

        assert_eq!(summaries.len(), 2, "the not-found album was not skipped");
        for summary in &summaries {
            assert!(!summary.title.is_empty());
        }
    }

    #[test]
    fn the_captured_liked_playlist_is_readable() {
        let mut body: serde_json::Value =
            serde_json::from_str(LIVE_LIKED_PLAYLISTS).expect("the fixture is JSON");
        let playlists: Vec<WirePlaylist> = serde_json::from_value(body["result"].take())
            .expect("another owner's answer reads the same");

        let summaries: Vec<_> = playlists.iter().filter_map(Playlist::from_wire).collect();

        assert_eq!(
            summaries.first().map(|summary| summary.id),
            Some(PlaylistId {
                owner_uid: 2_287_949_645,
                kind: 1_148_841
            }),
            "a liked playlist opens at its own owner's route, not this account's"
        );
        assert_eq!(
            summaries.first().map(|summary| summary.title.as_str()),
            Some("Мой 2025")
        );
        assert!(
            summaries
                .first()
                .and_then(|summary| summary.owner_name.as_deref())
                .is_some(),
            "a liked playlist names whoever made it, and the \
             captured answer names them"
        );
    }

    #[test]
    fn an_owner_with_no_name_falls_through_rather_than_captioning_a_blank() {
        let mut body: serde_json::Value =
            serde_json::from_str(LIVE_LIKED_PLAYLISTS).expect("the fixture is JSON");
        let mut playlists: Vec<WirePlaylist> =
            serde_json::from_value(body["result"].take()).expect("the captured answer is readable");

        let playlist = playlists.first_mut().expect("the fixture answers for one");
        playlist.owner = Some(WireOwner {
            name: Some("   ".to_string()),
            login: Some("ada".to_string()),
            ..WireOwner::default()
        });

        assert_eq!(
            Playlist::from_wire(playlist)
                .expect("still readable")
                .owner_name
                .as_deref(),
            Some("ada")
        );

        playlist.owner = Some(WireOwner {
            login: Some(String::new()),
            ..WireOwner::default()
        });
        assert_eq!(
            Playlist::from_wire(playlist)
                .expect("still readable")
                .owner_name,
            None,
            "a playlist nobody is named for must reduce to no second line, not \
             to a blank one"
        );
    }

    #[test]
    fn the_captured_playlists_are_readable() {
        let mut body: serde_json::Value =
            serde_json::from_str(LIVE_PLAYLISTS).expect("the fixture is JSON");
        let playlists: Vec<WirePlaylist> =
            serde_json::from_value(body["result"].take()).expect("the captured answer is readable");

        let summaries: Vec<_> = playlists.iter().filter_map(Playlist::from_wire).collect();

        assert_eq!(summaries.len(), playlists.len());
        assert!(
            summaries
                .iter()
                .all(|summary| summary.track_count.is_some()),
            "the service states a track count for an own playlist"
        );
    }

    fn album(body: &str) -> Option<Album> {
        Album::from_wire(&serde_json::from_str(body).expect("the wire model accepts this body"))
    }

    fn playlist(body: &str) -> Option<Playlist> {
        Playlist::from_wire(&serde_json::from_str(body).expect("the wire model accepts this body"))
    }

    #[test]
    fn an_albums_artists_are_joined_and_blank_ones_dropped() {
        let artists = |names: &str| {
            album(&format!(r#"{{"id":"1","title":"a","artists":{names}}}"#))
                .expect("a readable album")
                .artists
        };

        assert_eq!(
            artists(r#"[{"name":"Aigel"},{"name":" "},{"name":"Мукка"}]"#),
            "Aigel, Мукка"
        );
        assert_eq!(artists(r#"[{"name":""},{}]"#), "");
    }

    #[test]
    fn each_artist_of_an_album_keeps_its_id() {
        let body = r#"{"id":1,"title":"a","artists":[
            {"id":"7","name":"Aigel"},{"id":8,"name":" "},{"id":0,"name":"Гость"},{"name":"Мукка"}]}"#;
        let refs = album(body).expect("a readable album").artist_refs;

        let refs: Vec<_> = refs
            .iter()
            .map(|artist| (artist.id, artist.name.as_str()))
            .collect();
        assert_eq!(refs, [(Some(7), "Aigel"), (None, "Гость"), (None, "Мукка")]);
    }

    #[test]
    fn an_album_without_an_id_or_a_title_is_skipped() {
        assert_eq!(album(r#"{"title":"Без id"}"#), None);
        assert_eq!(album(r#"{"id":2,"title":"  "}"#), None);
        assert_eq!(album(r#"{"id":3}"#), None);
    }

    #[test]
    fn a_playlist_missing_half_its_id_is_skipped() {
        assert_eq!(playlist(r#"{"uid":1,"title":"a"}"#), None);
        assert_eq!(playlist(r#"{"kind":1,"title":"a"}"#), None);
    }

    #[test]
    fn a_playlist_needs_neither_a_cover_nor_a_track_count() {
        let playlist = playlist(r#"{"uid":1,"kind":1010,"title":"Вечер","owner":{"login":"ada"}}"#)
            .expect("a readable playlist");

        assert_eq!(playlist.cover_uri, None);
        assert_eq!(playlist.track_count, None);
        assert_eq!(playlist.owner_name.as_deref(), Some("ada"));
    }

    #[test]
    fn the_captured_new_playlist_is_readable() {
        let created: WirePlaylist =
            serde_json::from_str::<Envelope<_>>(include_str!("../fixtures/playlist_created.json"))
                .expect("the fixture is readable")
                .into_result("creating a playlist")
                .expect("no error in the envelope");
        let playlist = Playlist::from_wire(&created).expect("a readable playlist");

        assert_eq!(playlist.title, "Вечер");
        assert_eq!(playlist.track_count, Some(0));
    }
}
