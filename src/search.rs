use serde::Deserialize;

use crate::library::{Album, Artist, Playlist, WireAlbum, WireArtistDetail, WirePlaylist};
use crate::track::{Track, WireTrack};

/// What to search for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    /// Search everything. The page still holds only the tracks.
    All,
    /// Tracks only.
    Tracks,
    /// Artists only.
    Artists,
    /// Albums only.
    Albums,
    /// Playlists only.
    Playlists,
}

impl SearchScope {
    /// The value of the service's `type` parameter.
    pub(crate) const fn type_param(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Tracks => "track",
            Self::Artists => "artist",
            Self::Albums => "album",
            Self::Playlists => "playlist",
        }
    }
}

/// One page of search results. Only the list that the scope asked for is filled.
///
/// [`LAST_SEARCH_PAGE`] is the last page. The service also sends a total, but it
/// changes between identical requests and exceeds what can be reached, so it is not
/// exposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    /// The tracks found.
    pub tracks: Vec<Track>,
    /// The artists found.
    pub artists: Vec<Artist>,
    /// The albums found.
    pub albums: Vec<Album>,
    /// The playlists found.
    pub playlists: Vec<Playlist>,
    /// The page that was asked for.
    pub page: u32,
    /// The page size the service reported. Results that cannot be read are skipped,
    /// so a page can hold fewer without being the last.
    pub per_page: u32,
}

/// The last page the service answers for. Pages start at 0.
///
/// A later page is an HTTP 400, even when the query has more matches.
pub const LAST_SEARCH_PAGE: u32 = 99;

/// The page size assumed when the answer has no section to read it from.
const ASSUMED_PER_PAGE: u32 = 20;

/// A `search` response.
#[derive(Debug, Deserialize)]
pub(crate) struct SearchResults {
    tracks: Option<SearchSection<WireTrack>>,
    artists: Option<SearchSection<WireArtistDetail>>,
    albums: Option<SearchSection<WireAlbum>>,
    playlists: Option<SearchSection<WirePlaylist>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchSection<T> {
    per_page: Option<u32>,
    results: Vec<T>,
}

impl<T> SearchSection<T> {
    /// The page size, and the results that `convert` can read.
    fn read<R>(section: Option<Self>, convert: impl Fn(&T) -> Option<R>) -> (u32, Vec<R>) {
        section.map_or((ASSUMED_PER_PAGE, Vec::new()), |section| {
            (
                section.per_page.unwrap_or(ASSUMED_PER_PAGE),
                section.results.iter().filter_map(convert).collect(),
            )
        })
    }
}

impl SearchResults {
    /// Read the section that `scope` asks for. `All` reads the tracks.
    pub(crate) fn into_page(self, scope: SearchScope, page: u32) -> SearchPage {
        let mut found = SearchPage {
            tracks: Vec::new(),
            artists: Vec::new(),
            albums: Vec::new(),
            playlists: Vec::new(),
            page,
            per_page: ASSUMED_PER_PAGE,
        };

        match scope {
            SearchScope::All | SearchScope::Tracks => {
                (found.per_page, found.tracks) =
                    SearchSection::read(self.tracks, WireTrack::to_titled_track);
            }
            SearchScope::Artists => {
                (found.per_page, found.artists) =
                    SearchSection::read(self.artists, Artist::from_wire);
            }
            SearchScope::Albums => {
                (found.per_page, found.albums) = SearchSection::read(self.albums, Album::from_wire);
            }
            SearchScope::Playlists => {
                (found.per_page, found.playlists) =
                    SearchSection::read(self.playlists, Playlist::from_wire);
            }
        }

        found
    }
}

impl SearchPage {
    /// How many results this page holds, of any kind.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.tracks.len() + self.artists.len() + self.albums.len() + self.playlists.len()
    }

    /// Whether the page holds no results.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracklist::PlaylistId;

    fn page(scope: SearchScope, page: u32, body: &str) -> SearchPage {
        serde_json::from_str::<SearchResults>(body)
            .expect("the wire model must accept this body")
            .into_page(scope, page)
    }

    #[test]
    fn an_absent_section_is_an_empty_page() {
        let page = page(SearchScope::Tracks, 4, "{}");

        assert!(page.is_empty());
        assert_eq!(page.page, 4, "the page asked for is echoed back");
        assert_eq!(page.per_page, ASSUMED_PER_PAGE);
    }

    #[test]
    fn a_section_reports_its_own_page_size() {
        let page = page(
            SearchScope::Tracks,
            1,
            r#"{"perPage":99,"tracks":{"perPage":30,"total":43588,"results":[
                {"id":"364729","title":"Хмурый","durationMs":180000,
                 "artists":[{"name":"Aigel"}],"albums":[{"id":9018708}]}
            ]}}"#,
        );

        assert_eq!(page.per_page, 30, "the outer page size was read");
        assert_eq!(page.page, 1);
        assert_eq!(page.len(), 1);
        assert_eq!(page.tracks[0].id, "364729");
        assert_eq!(page.tracks[0].artists, "Aigel");
    }

    #[test]
    fn one_unreadable_result_does_not_fail_the_page() {
        let page = page(
            SearchScope::Tracks,
            0,
            r#"{"tracks":{"perPage":20,"results":[
                {"title":"Без id"},
                {"id":"1","title":"Читается"}
            ]}}"#,
        );

        assert_eq!(page.tracks.len(), 1);
        assert_eq!(page.tracks[0].title, "Читается");
    }

    #[test]
    fn a_scope_reads_only_its_own_section() {
        let body = r#"{
            "tracks":{"perPage":20,"results":[{"id":"1","title":"Трек"}]},
            "artists":{"perPage":10,"results":[{"id":3,"name":"Каста"}]},
            "albums":{"perPage":10,"results":[
                {"id":2,"title":"Пыль","artists":[{"name":"Aigel"}]}
            ]},
            "playlists":{"perPage":10,"results":[
                {"uid":457553308,"kind":5097198,"title":"Аигел и другие","trackCount":20}
            ]}
        }"#;

        for scope in [SearchScope::All, SearchScope::Tracks] {
            let tracks = page(scope, 0, body);
            assert_eq!((tracks.len(), tracks.tracks.len()), (1, 1));
        }

        let artists = page(SearchScope::Artists, 0, body);
        assert_eq!(artists.len(), 1);
        assert_eq!(artists.artists[0].name, "Каста");

        let albums = page(SearchScope::Albums, 0, body);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums.albums[0].id, 2);
        assert_eq!(albums.albums[0].artists, "Aigel");
        assert_eq!(albums.per_page, 10);

        let playlists = page(SearchScope::Playlists, 0, body);
        assert_eq!(playlists.len(), 1);
        assert_eq!(
            playlists.playlists[0].id,
            PlaylistId {
                owner_uid: 457_553_308,
                kind: 5_097_198,
            }
        );
        assert_eq!(playlists.playlists[0].track_count, Some(20));
    }
}
