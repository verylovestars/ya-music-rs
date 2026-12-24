//! Lyrics, similar tracks, artist pages, the chart and search suggestions.

use serde::Deserialize;

use crate::library::{Album, Artist, WireAlbum, WireArtistDetail};
use crate::track::{Track, WireTrack};
use crate::wire::non_blank;

/// How lyrics are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LyricsFormat {
    /// Plain text.
    #[default]
    Text,
    /// LRC: every line starts with its time, such as `[01:02.34]`.
    Lrc,
}

impl LyricsFormat {
    /// The service's name for the format.
    pub(crate) const fn param(self) -> &'static str {
        match self {
            Self::Text => "TEXT",
            Self::Lrc => "LRC",
        }
    }
}

/// A track's lyrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lyrics {
    /// The lyrics, in the requested format.
    pub text: String,
    /// The format of `text`.
    pub format: LyricsFormat,
    /// The songwriters, when the service named them.
    pub writers: Vec<String>,
}

/// A `tracks/{id}/lyrics` response: where the lyrics are, not the lyrics.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LyricsInfo {
    pub(crate) download_url: String,
    #[serde(default)]
    pub(crate) writers: Vec<String>,
}

/// A `tracks/{id}/similar` response.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SimilarTracks {
    similar_tracks: Vec<WireTrack>,
}

impl SimilarTracks {
    pub(crate) fn into_tracks(self) -> Vec<Track> {
        self.similar_tracks
            .iter()
            .filter_map(WireTrack::to_titled_track)
            .collect()
    }
}

/// A `search/suggest` response.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Suggestions {
    pub(crate) suggestions: Vec<String>,
}

impl Suggestions {
    pub(crate) fn into_list(self) -> Vec<String> {
        self.suggestions
            .into_iter()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect()
    }
}

/// One page of a longer list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    /// The items on this page.
    pub items: Vec<T>,
    /// This page's number, starting at 0.
    pub page: u32,
    /// How many items a full page holds.
    pub per_page: u32,
    /// How many items there are on all pages together.
    pub total: u32,
}

impl<T> Page<T> {
    /// Whether a page follows this one.
    #[must_use]
    pub fn has_next(&self) -> bool {
        let seen = u64::from(self.page + 1) * u64::from(self.per_page);
        self.per_page > 0 && seen < u64::from(self.total)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Pager {
    page: u32,
    per_page: u32,
    total: u32,
}

/// An `artists/{id}/tracks` response.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ArtistTracks {
    pager: Pager,
    tracks: Vec<WireTrack>,
}

impl ArtistTracks {
    pub(crate) fn into_page(self) -> Page<Track> {
        Page {
            items: self
                .tracks
                .iter()
                .filter_map(WireTrack::to_titled_track)
                .collect(),
            page: self.pager.page,
            per_page: self.pager.per_page,
            total: self.pager.total,
        }
    }
}

/// An `artists/{id}/direct-albums` response.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ArtistAlbums {
    pager: Pager,
    albums: Vec<WireAlbum>,
}

impl ArtistAlbums {
    pub(crate) fn into_page(self) -> Page<Album> {
        Page {
            items: self.albums.iter().filter_map(Album::from_wire).collect(),
            page: self.pager.page,
            per_page: self.pager.per_page,
            total: self.pager.total,
        }
    }
}

/// An `artists/{id}/similar` response.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SimilarArtists {
    similar_artists: Vec<WireArtistDetail>,
}

impl SimilarArtists {
    pub(crate) fn into_artists(self) -> Vec<Artist> {
        self.similar_artists
            .iter()
            .filter_map(Artist::from_wire)
            .collect()
    }
}

/// What an artist's page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistOverview {
    /// The artist.
    pub artist: Artist,
    /// The genre ids, for example `rusrap`. [`crate::Client::genres`] has the titles.
    pub genre_ids: Vec<String>,
    /// About the artist, when the service has a text.
    pub description: Option<String>,
    /// How many accounts like the artist.
    pub likes: Option<u64>,
    /// How many listeners the artist had in the last month.
    pub monthly_listeners: Option<u64>,
    /// The most popular tracks. [`crate::Client::artist_tracks`] has all of them.
    pub popular_tracks: Vec<Track>,
    /// Some of the artist's own albums. [`crate::Client::artist_albums`] has all of
    /// them.
    pub albums: Vec<Album>,
    /// Some of the other albums the artist appears on.
    pub appears_on: Vec<Album>,
    /// Some similar artists. [`crate::Client::similar_artists`] has more.
    pub similar_artists: Vec<Artist>,
}

/// An `artists/{id}/brief-info` response.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ArtistInfo {
    artist: WireArtistDetail,
    stats: Option<ArtistStats>,
    popular_tracks: Vec<WireTrack>,
    albums: Vec<WireAlbum>,
    also_albums: Vec<WireAlbum>,
    similar_artists: Vec<WireArtistDetail>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ArtistStats {
    last_month_listeners: Option<u64>,
}

impl ArtistInfo {
    /// `None` when the artist has no id or name, as for an unknown id.
    pub(crate) fn into_overview(self) -> Option<ArtistOverview> {
        let albums = |albums: &[WireAlbum]| albums.iter().filter_map(Album::from_wire).collect();

        Some(ArtistOverview {
            artist: Artist::from_wire(&self.artist)?,
            description: self
                .artist
                .description
                .as_ref()
                .and_then(|description| non_blank(description.text.as_deref())),
            likes: self.artist.likes_count,
            genre_ids: self.artist.genres,
            monthly_listeners: self.stats.and_then(|stats| stats.last_month_listeners),
            popular_tracks: self
                .popular_tracks
                .iter()
                .filter_map(WireTrack::to_titled_track)
                .collect(),
            albums: albums(&self.albums),
            appears_on: albums(&self.also_albums),
            similar_artists: self
                .similar_artists
                .iter()
                .filter_map(Artist::from_wire)
                .collect(),
        })
    }
}

/// How a chart entry moved since the last chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChartMovement {
    /// It rose by this many places.
    Up(u32),
    /// It fell by this many places.
    Down(u32),
    /// It kept its place, or the service did not say.
    Same,
    /// It was not in the last chart.
    New,
}

/// One place in the chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartEntry {
    /// The place, starting at 1.
    pub position: u32,
    /// How it moved.
    pub movement: ChartMovement,
    /// How many listeners the track had, when the service said.
    pub listeners: Option<u64>,
    /// The track.
    pub track: Track,
}

/// A `landing3/chart` response.
#[derive(Debug, Deserialize)]
pub(crate) struct ChartResult {
    chart: ChartPlaylist,
}

#[derive(Debug, Deserialize)]
struct ChartPlaylist {
    #[serde(default)]
    tracks: Vec<ChartItem>,
}

#[derive(Debug, Deserialize)]
struct ChartItem {
    track: Option<WireTrack>,
    chart: Option<ChartPlace>,
}

#[derive(Debug, Deserialize)]
struct ChartPlace {
    position: u32,
    progress: Option<String>,
    listeners: Option<u64>,
    /// Negative for an entry that fell.
    #[serde(default)]
    shift: i64,
}

impl ChartPlace {
    fn movement(&self) -> ChartMovement {
        let places = u32::try_from(self.shift.unsigned_abs()).unwrap_or(u32::MAX);
        match self.progress.as_deref() {
            Some("up") => ChartMovement::Up(places),
            Some("down") => ChartMovement::Down(places),
            Some("new") => ChartMovement::New,
            _ => ChartMovement::Same,
        }
    }
}

impl ChartResult {
    pub(crate) fn into_entries(self) -> Vec<ChartEntry> {
        self.chart
            .tracks
            .iter()
            .filter_map(|item| {
                let place = item.chart.as_ref()?;

                Some(ChartEntry {
                    position: place.position,
                    movement: place.movement(),
                    listeners: place.listeners,
                    track: item.track.as_ref()?.to_titled_track()?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overview_reads_every_section() {
        let body = r#"{"artist":{"id":"3","name":"Каста","genres":["rusrap"],"likesCount":5,
                "description":{"text":"Группа"}},
            "stats":{"lastMonthListeners":7},
            "popularTracks":[{"id":1,"title":"A"},{"id":2}],
            "albums":[{"id":10,"title":"Own"}],"alsoAlbums":[{"id":11,"title":"Other"}],
            "similarArtists":[{"id":4,"name":"Ноггано"},{"name":"no id"}]}"#;
        let overview = serde_json::from_str::<ArtistInfo>(body)
            .expect("decodes")
            .into_overview()
            .expect("an artist");

        assert_eq!(overview.artist.id, 3);
        assert_eq!(overview.genre_ids, ["rusrap"]);
        assert_eq!(overview.description.as_deref(), Some("Группа"));
        assert_eq!(
            (overview.likes, overview.monthly_listeners),
            (Some(5), Some(7))
        );
        assert_eq!(overview.popular_tracks.len(), 1);
        assert_eq!(overview.albums[0].id, 10);
        assert_eq!(overview.appears_on[0].id, 11);
        assert_eq!(overview.similar_artists.len(), 1);
    }

    #[test]
    fn an_unknown_artist_has_no_overview() {
        let info: ArtistInfo =
            serde_json::from_str(r#"{"artist":{"id":"9","error":"not-found"}}"#).expect("decodes");

        assert!(info.into_overview().is_none());
    }

    #[test]
    fn a_chart_entry_needs_a_track_and_a_place() {
        let entry = |id: u32, chart: &str| {
            format!(r#"{{"track":{{"id":{id},"title":"T"}},"chart":{chart}}}"#)
        };
        let body = format!(
            r#"{{"chart":{{"tracks":[{},{},{},{},{{"id":5}}]}}}}"#,
            entry(
                1,
                r#"{"position":1,"progress":"up","shift":2,"listeners":594}"#
            ),
            entry(2, r#"{"position":2,"progress":"down","shift":-3}"#),
            entry(3, r#"{"position":3,"progress":"new","shift":0}"#),
            entry(4, r#"{"position":4,"progress":"same"}"#),
        );
        let entries = serde_json::from_str::<ChartResult>(&body)
            .expect("decodes")
            .into_entries();

        let movements: Vec<_> = entries.iter().map(|entry| entry.movement).collect();
        assert_eq!(
            movements,
            [
                ChartMovement::Up(2),
                ChartMovement::Down(3),
                ChartMovement::New,
                ChartMovement::Same
            ]
        );
        assert_eq!(entries[0].listeners, Some(594));
    }

    #[test]
    fn similar_tracks_skip_the_unreadable() {
        let body = r#"{"track":{"id":1,"title":"Seed"},"similarTracks":[
            {"id":2,"title":"A","albums":[{"id":7}]},{"title":"no id"},{"id":"3","title":"B"}]}"#;
        let tracks = serde_json::from_str::<SimilarTracks>(body)
            .expect("decodes")
            .into_tracks();

        let ids: Vec<_> = tracks.iter().map(|track| track.id.as_str()).collect();
        assert_eq!(ids, ["2", "3"]);
        assert_eq!(tracks[0].album_id, Some(7));
    }

    #[test]
    fn blank_suggestions_are_dropped() {
        let body = r#"{"best":null,"suggestions":["daft punk"," ","daft punk one more time "]}"#;
        let list = serde_json::from_str::<Suggestions>(body)
            .expect("decodes")
            .into_list();

        assert_eq!(list, ["daft punk", "daft punk one more time"]);
    }

    #[test]
    fn an_artist_page_carries_its_pager() {
        let body = r#"{"pager":{"page":1,"perPage":2,"total":5},
            "tracks":[{"id":1,"title":"A"},{"id":2,"title":"B"}]}"#;
        let page = serde_json::from_str::<ArtistTracks>(body)
            .expect("decodes")
            .into_page();

        assert_eq!((page.page, page.per_page, page.total), (1, 2, 5));
        assert_eq!(page.items.len(), 2);
        assert!(page.has_next());
    }

    #[test]
    fn the_last_page_has_no_next() {
        let page = Page::<()> {
            items: Vec::new(),
            page: 2,
            per_page: 2,
            total: 5,
        };
        assert!(!page.has_next());

        let empty = Page::<()> {
            items: Vec::new(),
            page: 0,
            per_page: 0,
            total: 0,
        };
        assert!(!empty.has_next());
    }

    #[test]
    fn an_album_page_skips_unreadable_albums() {
        let body = r#"{"pager":{"page":0,"perPage":20,"total":2},
            "albums":[{"id":10,"title":"Discovery","artists":[{"name":"Daft Punk"}]},{"id":11}]}"#;
        let page = serde_json::from_str::<ArtistAlbums>(body)
            .expect("decodes")
            .into_page();

        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].artists, "Daft Punk");
    }

    #[test]
    fn the_lyrics_info_needs_only_a_url() {
        let info: LyricsInfo =
            serde_json::from_str(r#"{"downloadUrl":"https://x.test/l","lyricId":1}"#)
                .expect("decodes");

        assert_eq!(info.download_url, "https://x.test/l");
        assert!(info.writers.is_empty());
    }
}
