//! The favourite-artist picker that tunes an account's recommendations.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::genre::{Genre, WireGenre, flatten};
use crate::library::Artist;
use crate::wire::{WireCover, id_as_number, non_blank};

/// The genre id that means every genre.
const ALL_GENRES: &str = "all";

/// The id the service expects for a cell that is to be filled.
const EMPTY_CELL_ID: &str = "-1";

/// Where the wizard is opened from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WizardEntryPoint {
    /// The user signed in again.
    Relogin,
}

impl WizardEntryPoint {
    pub(crate) const fn param(self) -> &'static str {
        match self {
            Self::Relogin => "RELOGIN",
        }
    }
}

/// Which way the grid of artists grows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WizardGrowth {
    /// Down only.
    #[default]
    Vertical,
    /// Both down and sideways.
    BothDimensions,
}

impl WizardGrowth {
    const fn param(self) -> &'static str {
        match self {
            Self::Vertical => "VERTICAL",
            Self::BothDimensions => "BOTH_DIMENSIONS",
        }
    }
}

/// Whether the service wants the account to pick favourite artists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct WizardStatus {
    /// The wizard should be passed.
    #[serde(rename = "needToPassWizard")]
    pub needed: bool,
    /// The wizard should be offered after signing in again.
    #[serde(rename = "needToPassOnRelogin")]
    pub needed_on_relogin: bool,
    /// The wizard should be offered on the app's tabs.
    #[serde(rename = "needToPassOnTabs")]
    pub needed_on_tabs: bool,
}

/// A place in the grid of artists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub struct WizardPosition {
    /// The column.
    pub x: i32,
    /// The row.
    pub y: i32,
}

impl WizardPosition {
    fn to_body(self) -> Value {
        json!({ "x": self.x, "y": self.y })
    }
}

/// One cell of the grid, as the similar-artist requests describe it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WizardCell {
    /// The artist in the cell. `None` asks the service to fill it.
    pub artist_id: Option<u64>,
    /// Where the cell is.
    pub position: WizardPosition,
}

impl WizardCell {
    fn to_body(self) -> Value {
        let id = self
            .artist_id
            .map_or_else(|| EMPTY_CELL_ID.to_owned(), |id| id.to_string());

        json!({ "id": id, "coordinate": self.position.to_body() })
    }
}

/// An artist the wizard offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WizardArtist {
    /// The artist.
    pub artist: Artist,
    /// The artist's place in the grid.
    pub position: Option<WizardPosition>,
    /// The artist's genres.
    pub genres: Vec<Genre>,
    /// Whether the artist has a trailer.
    pub has_trailer: bool,
}

/// How far the account is through the wizard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WizardProgress {
    /// The hint to show the user.
    pub text: Option<String>,
    /// The service's name for the kind of hint, such as `COUNTER` or `ARTISTS`.
    pub kind: Option<String>,
    /// How many artists are picked.
    pub liked_count: Option<u32>,
    /// How many artists have to be picked.
    pub min_artists: Option<u32>,
    /// How many picks complete the wizard.
    pub pass_bound: Option<u32>,
    /// The upper bound on the number of picks.
    pub upper_bound: Option<u32>,
    /// Whether the wizard is finished.
    pub finished: bool,
}

/// Artists to pick from, and what is picked already.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WizardArtists {
    /// The artists offered.
    pub artists: Vec<WizardArtist>,
    /// The genres the wizard can be narrowed to.
    pub genres: Vec<Genre>,
    /// The artists picked so far, and the progress.
    pub likes: WizardLikes,
}

/// The artists picked so far, and the progress.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WizardLikes {
    /// The ids of the picked artists.
    pub artist_ids: Vec<u64>,
    /// How far the account is. `None` when the service did not say.
    pub progress: Option<WizardProgress>,
}

/// A response with artists, for the first grid and for similar artists.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireWizardArtists {
    artists: Vec<WireWizardArtist>,
    genres: Vec<WireGenre>,
    #[serde(flatten)]
    likes: WireWizardLikes,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct WireWizardArtist {
    #[serde(deserialize_with = "id_as_number")]
    id: Option<u64>,
    name: Option<String>,
    cover: Option<WireCover>,
    coordinate: Option<WizardPosition>,
    genres: Vec<WireGenre>,
    has_trailer: Option<bool>,
}

/// A response to picking an artist or taking a pick back.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireWizardLikes {
    liked_artists: Vec<WireArtistId>,
    progress: Option<WireWizardProgress>,
}

/// An id that is sent as a string or as a number.
#[derive(Debug, Deserialize)]
struct WireArtistId(#[serde(deserialize_with = "id_as_number")] Option<u64>);

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct WireWizardProgress {
    text: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    min_artists_for_passed_wizard: Option<u32>,
    count_of_liked_artists: Option<u32>,
    upper_bound_of_likes: Option<u32>,
    pass_bound_of_likes: Option<u32>,
    wizard_finished: Option<bool>,
}

impl WireWizardArtists {
    /// Artists without an id or a name are left out.
    pub(crate) fn into_artists(self) -> WizardArtists {
        WizardArtists {
            artists: self
                .artists
                .iter()
                .filter_map(WireWizardArtist::to_artist)
                .collect(),
            genres: flatten(&self.genres),
            likes: self.likes.into_likes(),
        }
    }
}

impl WireWizardArtist {
    fn to_artist(&self) -> Option<WizardArtist> {
        Some(WizardArtist {
            artist: Artist {
                id: self.id?,
                name: non_blank(self.name.as_deref())?,
                cover_uri: self.cover.as_ref().and_then(WireCover::first_uri),
            },
            position: self.coordinate,
            genres: flatten(&self.genres),
            has_trailer: self.has_trailer.unwrap_or_default(),
        })
    }
}

impl WireWizardLikes {
    pub(crate) fn into_likes(self) -> WizardLikes {
        WizardLikes {
            artist_ids: self.liked_artists.iter().filter_map(|id| id.0).collect(),
            progress: self.progress.map(|progress| WizardProgress {
                text: non_blank(progress.text.as_deref()),
                kind: non_blank(progress.kind.as_deref()),
                liked_count: progress.count_of_liked_artists,
                min_artists: progress.min_artists_for_passed_wizard,
                pass_bound: progress.pass_bound_of_likes,
                upper_bound: progress.upper_bound_of_likes,
                finished: progress.wizard_finished.unwrap_or_default(),
            }),
        }
    }
}

pub(crate) fn initial_body(
    genre_id: Option<&str>,
    width: u32,
    height: u32,
    growth: WizardGrowth,
) -> Value {
    json!({
        "genre": genre_id.unwrap_or(ALL_GENRES),
        "matrixWidth": width,
        "matrixHeight": height,
        "wizardType": growth.param(),
    })
}

pub(crate) fn similar_body(
    grid: &[WizardCell],
    genre_id: Option<&str>,
    growth: WizardGrowth,
) -> Value {
    let cells: Vec<Value> = grid.iter().map(|cell| cell.to_body()).collect();

    json!({
        "genre": genre_id.unwrap_or(ALL_GENRES),
        "currentArtists": cells,
        "wizardType": growth.param(),
    })
}

/// [`similar_body`], with the cell that was picked.
pub(crate) fn pick_body(
    picked: WizardCell,
    grid: &[WizardCell],
    genre_id: Option<&str>,
    growth: WizardGrowth,
) -> Value {
    let mut body = similar_body(grid, genre_id, growth);
    body["selectedArtist"] = picked.to_body();
    body
}

/// The id goes as a string here.
pub(crate) fn like_body(artist_id: u64) -> Value {
    json!({ "selectedArtist": artist_id.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: WizardCell = WizardCell {
        artist_id: Some(12345),
        position: WizardPosition { x: 1, y: 2 },
    };

    #[test]
    fn the_first_grid_covers_every_genre_unless_one_is_named() {
        assert_eq!(
            initial_body(Some("rock"), 3, 4, WizardGrowth::Vertical),
            json!({"genre": "rock", "matrixWidth": 3, "matrixHeight": 4, "wizardType": "VERTICAL"})
        );
        assert_eq!(
            initial_body(None, 9, 9, WizardGrowth::BothDimensions),
            json!({"genre": "all", "matrixWidth": 9, "matrixHeight": 9, "wizardType": "BOTH_DIMENSIONS"})
        );
    }

    #[test]
    fn a_cell_to_fill_is_sent_as_minus_one() {
        let empty = WizardCell {
            artist_id: None,
            position: WizardPosition { x: 0, y: 3 },
        };

        assert_eq!(
            similar_body(&[CELL, empty], None, WizardGrowth::Vertical),
            json!({
                "genre": "all",
                "currentArtists": [
                    {"id": "12345", "coordinate": {"x": 1, "y": 2}},
                    {"id": "-1", "coordinate": {"x": 0, "y": 3}},
                ],
                "wizardType": "VERTICAL",
            })
        );
    }

    #[test]
    fn a_pick_names_its_cell() {
        assert_eq!(
            pick_body(CELL, &[CELL], None, WizardGrowth::Vertical),
            json!({
                "genre": "all",
                "selectedArtist": {"id": "12345", "coordinate": {"x": 1, "y": 2}},
                "currentArtists": [{"id": "12345", "coordinate": {"x": 1, "y": 2}}],
                "wizardType": "VERTICAL",
            })
        );
        assert_eq!(like_body(12345), json!({"selectedArtist": "12345"}));
    }

    #[test]
    fn a_status_may_leave_flags_out() {
        let status: WizardStatus =
            serde_json::from_str(r#"{"needToPassWizard":true}"#).expect("readable");

        assert!(status.needed);
        assert!(!status.needed_on_relogin);
        assert!(!status.needed_on_tabs);
    }

    #[test]
    fn a_grid_is_read_and_odd_artists_are_left_out() {
        let body = r#"{
            "artists":[
                {"id":"12345","name":"Каста","cover":{"uri":"avatars.yandex.net/a/%%"},
                 "coordinate":{"x":3,"y":4},"genres":[{"id":"rusrap","title":"Русский рэп"}],
                 "hasTrailer":true},
                {"id":6,"name":"Баста"},
                {"name":"no id"},
                {"id":"7","name":" "}],
            "genres":[{"id":"rock","title":"Рок"}],
            "likedArtists":["12345",67890,"odd"],
            "progress":{"text":"Выберите ещё","type":"COUNTER","minArtistsForPassedWizard":5,
                "countOfLikedArtists":2,"upperBoundOfLikes":10,"passBoundOfLikes":6,
                "wizardFinished":false},
            "pumpkin":false}"#;
        let grid = serde_json::from_str::<WireWizardArtists>(body)
            .expect("readable")
            .into_artists();

        assert_eq!(
            grid.artists,
            [
                WizardArtist {
                    artist: Artist {
                        id: 12345,
                        name: "Каста".to_owned(),
                        cover_uri: Some("avatars.yandex.net/a/%%".to_owned()),
                    },
                    position: Some(WizardPosition { x: 3, y: 4 }),
                    genres: vec![Genre {
                        id: "rusrap".to_owned(),
                        title: "Русский рэп".to_owned(),
                    }],
                    has_trailer: true,
                },
                WizardArtist {
                    artist: Artist {
                        id: 6,
                        name: "Баста".to_owned(),
                        cover_uri: None,
                    },
                    position: None,
                    genres: Vec::new(),
                    has_trailer: false,
                },
            ]
        );
        assert_eq!(grid.genres.len(), 1);
        assert_eq!(grid.likes.artist_ids, [12345, 67890]);
        assert_eq!(
            grid.likes.progress,
            Some(WizardProgress {
                text: Some("Выберите ещё".to_owned()),
                kind: Some("COUNTER".to_owned()),
                liked_count: Some(2),
                min_artists: Some(5),
                pass_bound: Some(6),
                upper_bound: Some(10),
                finished: false,
            })
        );
    }

    #[test]
    fn the_answer_to_a_pick_is_read() {
        let read = |body| {
            serde_json::from_str::<WireWizardLikes>(body)
                .expect("readable")
                .into_likes()
        };

        assert_eq!(
            read(
                r#"{"likedArtists":["12345",67890],
                "progress":{"type":"ARTISTS","countOfLikedArtists":2,"wizardFinished":true}}"#
            ),
            WizardLikes {
                artist_ids: vec![12345, 67890],
                progress: Some(WizardProgress {
                    kind: Some("ARTISTS".to_owned()),
                    liked_count: Some(2),
                    finished: true,
                    ..WizardProgress::default()
                }),
            }
        );
        assert_eq!(
            read(r#"{"likedArtists":[]}"#),
            WizardLikes::default(),
            "taking back the last pick leaves nothing"
        );
    }

    #[test]
    fn an_empty_answer_is_an_empty_grid() {
        let grid: WireWizardArtists = serde_json::from_str("{}").expect("readable");

        assert_eq!(grid.into_artists(), WizardArtists::default());
    }
}
