//! Editing the account's playlists.

use serde_json::{Value, json};

use super::Client;
use crate::error::Error;
use crate::library::{Playlist, WirePlaylist};
use crate::tracklist::{PlaylistEntry, PlaylistId, PlaylistState, PlaylistWithTracks};

/// Who can see a playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistVisibility {
    /// Anyone with the link, and the owner's profile.
    Public,
    /// Only the owner.
    Private,
}

impl PlaylistVisibility {
    const fn param(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }
}

impl Client {
    /// Rename one of the account's playlists, and return it.
    pub async fn rename_playlist(&self, id: PlaylistId, title: &str) -> Result<Playlist, Error> {
        self.account_uid()?;

        let title = title.trim();
        if title.is_empty() {
            return Err(Error::InvalidArgument("a playlist needs a title"));
        }

        let request = self.endpoints.rename_playlist(id, title);
        self.edited_playlist(request, "renaming a playlist").await
    }

    /// Make one of the account's playlists public or private, and return it.
    pub async fn set_playlist_visibility(
        &self,
        id: PlaylistId,
        visibility: PlaylistVisibility,
    ) -> Result<Playlist, Error> {
        self.account_uid()?;

        let request = self.endpoints.playlist_visibility(id, visibility.param());
        self.edited_playlist(request, "changing a playlist's visibility")
            .await
    }

    /// Delete one of the account's playlists.
    pub async fn delete_playlist(&self, id: PlaylistId) -> Result<(), Error> {
        self.account_uid()?;

        self.submit(self.endpoints.delete_playlist(id), "deleting a playlist")
            .await
    }

    /// Add tracks to the end of one of the account's playlists, in the given order,
    /// and return the playlist.
    ///
    /// Looks the tracks up first, because the service wants each track's album.
    pub async fn add_playlist_tracks(
        &self,
        id: PlaylistId,
        track_ids: &[String],
    ) -> Result<Playlist, Error> {
        self.insert_playlist_tracks(id, None, track_ids).await
    }

    /// Insert tracks into one of the account's playlists at position `at`, counted
    /// from 0, or at the end when `at` is `None`. Returns the playlist.
    pub async fn insert_playlist_tracks(
        &self,
        id: PlaylistId,
        at: Option<usize>,
        track_ids: &[String],
    ) -> Result<Playlist, Error> {
        self.account_uid()?;
        if track_ids.is_empty() {
            return Err(Error::InvalidArgument("no tracks to add"));
        }

        let state = self.playlist_state(id).await?;
        let at = at.unwrap_or(state.entries.len());
        if at > state.entries.len() {
            return Err(Error::InvalidArgument(
                "the position is past the playlist's end",
            ));
        }

        let album_ids: std::collections::HashMap<String, u64> = self
            .tracks(track_ids)
            .await?
            .into_iter()
            .filter_map(|track| Some((track.id, track.album_id?)))
            .collect();
        let entries: Vec<PlaylistEntry> = track_ids
            .iter()
            .map(|track_id| PlaylistEntry {
                track_id: track_id.clone(),
                album_id: album_ids.get(track_id).copied(),
            })
            .collect();

        let diff = insert_diff(at, &entries);
        let request = self.endpoints.change_playlist(id, state.revision, &diff);
        self.edited_playlist(request, "adding tracks to a playlist")
            .await
    }

    /// Remove every occurrence of the given tracks from one of the account's
    /// playlists, and return the playlist. Tracks that are not in it are ignored.
    pub async fn remove_playlist_tracks(
        &self,
        id: PlaylistId,
        track_ids: &[String],
    ) -> Result<Playlist, Error> {
        self.account_uid()?;

        let state = self.playlist_state(id).await?;
        let ranges = removal_ranges(&state.entries, track_ids);

        let mut revision = state.revision;
        let mut latest = None;
        // From the end, so earlier positions stay valid after each edit.
        for (from, to) in ranges {
            let removed: Vec<PlaylistEntry> =
                state.entries[from..to].iter().flatten().cloned().collect();
            let diff = delete_diff(from, to, &removed);
            let request = self.endpoints.change_playlist(id, revision, &diff);
            let edited: WirePlaylist = self
                .fetch(request, "removing tracks from a playlist")
                .await?;

            revision = edited.revision.unwrap_or(revision + 1);
            latest = Some(edited);
        }

        match latest {
            Some(edited) => Playlist::from_wire(&edited).ok_or_else(no_playlist),
            None => self
                .playlists(&[id])
                .await?
                .into_iter()
                .next()
                .ok_or_else(|| Error::NotFound(format!("playlist {id}"))),
        }
    }

    async fn playlist_state(&self, id: PlaylistId) -> Result<PlaylistState, Error> {
        let request = self.endpoints.playlist_with_tracks(id);
        let playlist: PlaylistWithTracks = self.fetch(request, "the playlist").await?;

        playlist
            .state()
            .ok_or_else(|| Error::MalformedResponse("the playlist has no revision".to_owned()))
    }

    async fn edited_playlist(
        &self,
        request: reqwest::RequestBuilder,
        subject: &'static str,
    ) -> Result<Playlist, Error> {
        let edited: WirePlaylist = self.fetch(request, subject).await?;

        Playlist::from_wire(&edited).ok_or_else(no_playlist)
    }
}

fn no_playlist() -> Error {
    Error::MalformedResponse("the edited playlist has no owner, kind or title".to_owned())
}

fn insert_diff(at: usize, entries: &[PlaylistEntry]) -> Value {
    json!([{
        "op": "insert",
        "at": at,
        "tracks": entries.iter().map(PlaylistEntry::to_json).collect::<Vec<_>>(),
    }])
}

/// `to` is exclusive.
fn delete_diff(from: usize, to: usize, entries: &[PlaylistEntry]) -> Value {
    json!([{
        "op": "delete",
        "from": from,
        "to": to,
        "tracks": entries.iter().map(PlaylistEntry::to_json).collect::<Vec<_>>(),
    }])
}

/// The runs of entries to remove, as `from..to`, last run first.
fn removal_ranges(entries: &[Option<PlaylistEntry>], track_ids: &[String]) -> Vec<(usize, usize)> {
    let doomed = |entry: &Option<PlaylistEntry>| {
        entry
            .as_ref()
            .is_some_and(|entry| track_ids.contains(&entry.track_id))
    };

    let mut ranges = Vec::new();
    let mut start = None;
    for (index, entry) in entries.iter().enumerate() {
        match (doomed(entry), start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                ranges.push((from, index));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        ranges.push((from, entries.len()));
    }

    ranges.reverse();
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> PlaylistEntry {
        PlaylistEntry {
            track_id: id.to_owned(),
            album_id: Some(1),
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn runs_are_removed_from_the_end() {
        let entries = [
            Some(entry("a")),
            Some(entry("b")),
            Some(entry("c")),
            None,
            Some(entry("b")),
            Some(entry("a")),
        ];

        assert_eq!(
            removal_ranges(&entries, &ids(&["a", "b"])),
            [(4, 6), (0, 2)]
        );
        assert_eq!(removal_ranges(&entries, &ids(&["z"])), []);
        assert_eq!(removal_ranges(&entries, &ids(&["c"])), [(2, 3)]);
    }

    #[test]
    fn an_insert_names_each_track_and_album() {
        let entries = [
            PlaylistEntry {
                track_id: "5".to_owned(),
                album_id: Some(9),
            },
            PlaylistEntry {
                track_id: "6".to_owned(),
                album_id: None,
            },
        ];

        assert_eq!(
            insert_diff(3, &entries),
            json!([{"op":"insert","at":3,"tracks":[{"id":"5","albumId":"9"},{"id":"6"}]}])
        );
    }

    #[test]
    fn a_delete_names_its_range() {
        let removed = [PlaylistEntry {
            track_id: "5".to_owned(),
            album_id: Some(9),
        }];

        assert_eq!(
            delete_diff(2, 3, &removed),
            json!([{"op":"delete","from":2,"to":3,"tracks":[{"id":"5","albumId":"9"}]}])
        );
    }

    #[test]
    fn the_captured_playlist_has_a_revision() {
        let body = std::fs::read_to_string("fixtures/playlist_detail.json").expect("fixture");
        let playlist: crate::wire::Envelope<PlaylistWithTracks> =
            serde_json::from_str(&body).expect("decodes");
        let playlist = playlist.into_result("the playlist").expect("a result");

        if let Some(state) = playlist.state() {
            assert!(
                state
                    .entries
                    .iter()
                    .flatten()
                    .all(|e| !e.track_id.is_empty())
            );
        }
    }
}
