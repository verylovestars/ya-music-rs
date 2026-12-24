use std::time::Duration;

use serde::Deserialize;

use crate::wire::{WireArtist, id_as_number, id_as_string, join_artist_names, non_blank};

/// A track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// The track's id.
    pub id: String,
    /// The title. Empty when the service named none.
    pub title: String,
    /// The artists' names, joined with commas. Empty when the service named none.
    pub artists: String,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
    /// The track's length, when known.
    pub duration: Option<Duration>,
    /// The id of the first album the service lists for this track.
    pub album_id: Option<u64>,
    /// The genre id of that album, for example `rusrap`. [`crate::Client::genres`]
    /// has the titles.
    pub genre_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireTrack {
    #[serde(deserialize_with = "id_as_string")]
    id: Option<String>,
    title: Option<String>,
    duration_ms: Option<u64>,
    cover_uri: Option<String>,
    artists: Vec<WireArtist>,
    albums: Vec<WireTrackAlbum>,
    pub(crate) available: Option<bool>,
    pub(crate) available_for_premium_users: Option<bool>,
    pub(crate) available_full_without_permission: Option<bool>,
    preview_duration_ms: Option<u64>,
}

/// An album as a track lists it.
#[derive(Debug, Deserialize)]
struct WireTrackAlbum {
    #[serde(default, deserialize_with = "id_as_number")]
    id: Option<u64>,
    genre: Option<String>,
}

impl WireTrack {
    /// `None` when the id is missing. The title can be empty, as it is for some
    /// tracks that are no longer available.
    pub(crate) fn to_track(&self) -> Option<Track> {
        let album = self.albums.first();

        Some(Track {
            id: non_blank(self.id.as_deref())?,
            title: non_blank(self.title.as_deref()).unwrap_or_default(),
            artists: join_artist_names(&self.artists).unwrap_or_default(),
            cover_uri: non_blank(self.cover_uri.as_deref()),
            duration: self.duration_ms.map(Duration::from_millis),
            album_id: album.and_then(|album| album.id),
            genre_id: album.and_then(|album| non_blank(album.genre.as_deref())),
        })
    }

    /// `None` when the id or the title is missing.
    pub(crate) fn to_titled_track(&self) -> Option<Track> {
        self.to_track().filter(|track| !track.title.is_empty())
    }

    pub(crate) fn preview_duration(&self) -> Option<Duration> {
        self.preview_duration_ms.map(Duration::from_millis)
    }
}

/// A `likes/tracks` or `dislikes/tracks` response.
#[derive(Debug, Deserialize)]
pub(crate) struct ReactedTracks {
    library: ReactedTrackList,
}

#[derive(Debug, Deserialize)]
struct ReactedTrackList {
    tracks: Vec<ReactedTrack>,
}

#[derive(Debug, Deserialize)]
struct ReactedTrack {
    #[serde(default, deserialize_with = "id_as_string")]
    id: Option<String>,
}

impl ReactedTracks {
    pub(crate) fn into_ids(self) -> Vec<String> {
        self.library
            .tracks
            .into_iter()
            .filter_map(|track| track.id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(id: u64, genre: Option<&str>) -> WireTrackAlbum {
        WireTrackAlbum {
            id: Some(id),
            genre: genre.map(ToString::to_string),
        }
    }

    fn track(albums: Vec<WireTrackAlbum>) -> WireTrack {
        WireTrack {
            id: Some("42".to_string()),
            title: Some("Хмурый".to_string()),
            albums,
            ..WireTrack::default()
        }
    }

    #[test]
    fn the_genre_comes_from_the_same_first_album_as_the_id() {
        let reduced = track(vec![album(1, Some("rusrap")), album(2, Some("pop"))])
            .to_titled_track()
            .expect("an id and a title are enough");

        assert_eq!(reduced.genre_id.as_deref(), Some("rusrap"));
        assert_eq!(reduced.album_id, Some(1));
    }

    #[test]
    fn a_track_with_no_album_genre_still_reduces() {
        let none = track(Vec::new()).to_titled_track().expect("still a row");
        assert_eq!(none.genre_id, None);
        assert_eq!(none.album_id, None);

        let untagged = track(vec![album(1, None)])
            .to_titled_track()
            .expect("still a row");
        assert_eq!(untagged.genre_id, None);

        let blank = track(vec![album(1, Some("  "))])
            .to_titled_track()
            .expect("a row");
        assert_eq!(blank.genre_id, None, "a blank genre is an absent one");
    }
}
