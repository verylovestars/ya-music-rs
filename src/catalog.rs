//! Lyrics, similar tracks, artist pages and search suggestions.

use serde::Deserialize;

use crate::library::{Album, WireAlbum};
use crate::track::{Track, WireTrack};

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

#[cfg(test)]
mod tests {
    use super::*;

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
