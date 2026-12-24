//! Reactions and likes on tracks, artists, albums and playlists.

use super::Client;
use crate::endpoints::{LikeTarget, Reaction, Toggle};
use crate::error::Error;
use crate::library::{Artist, WireArtistDetail};
use crate::track::ReactedTracks;
use crate::tracklist::PlaylistId;

impl Client {
    /// The ids of the account's liked tracks.
    pub async fn liked_track_ids(&self) -> Result<Vec<String>, Error> {
        self.reacted_track_ids(Reaction::Like).await
    }

    /// The ids of the account's disliked tracks, in the service's order.
    pub async fn disliked_track_ids(&self) -> Result<Vec<String>, Error> {
        self.reacted_track_ids(Reaction::Dislike).await
    }

    async fn reacted_track_ids(&self, reaction: Reaction) -> Result<Vec<String>, Error> {
        let request = self.endpoints.reacted_tracks(self.account_uid()?, reaction);
        let answer: ReactedTracks = self.fetch(request, "the track list").await?;

        Ok(answer.into_ids())
    }

    /// Add a track to the account's liked tracks.
    pub async fn like_track(&self, track_id: &str) -> Result<(), Error> {
        self.set_track_reaction(track_id, Reaction::Like, Toggle::Add)
            .await
    }

    /// Remove a track from the account's liked tracks.
    pub async fn unlike_track(&self, track_id: &str) -> Result<(), Error> {
        self.set_track_reaction(track_id, Reaction::Like, Toggle::Remove)
            .await
    }

    /// Dislike a track. The service also drops an existing like.
    pub async fn dislike_track(&self, track_id: &str) -> Result<(), Error> {
        self.set_track_reaction(track_id, Reaction::Dislike, Toggle::Add)
            .await
    }

    /// Remove a dislike from a track.
    pub async fn undislike_track(&self, track_id: &str) -> Result<(), Error> {
        self.set_track_reaction(track_id, Reaction::Dislike, Toggle::Remove)
            .await
    }

    async fn set_track_reaction(
        &self,
        track_id: &str,
        reaction: Reaction,
        toggle: Toggle,
    ) -> Result<(), Error> {
        let request =
            self.endpoints
                .set_track_reaction(self.account_uid()?, track_id, reaction, toggle);

        self.submit(request, "the track reaction").await
    }

    /// The artists the account dislikes, in the service's order.
    ///
    /// The liked ones are in [`Client::likes_snapshot`].
    pub async fn disliked_artists(&self) -> Result<Vec<Artist>, Error> {
        let request = self.endpoints.disliked_artists(self.account_uid()?);
        let answered: Vec<WireArtistDetail> = self.fetch(request, "the disliked artists").await?;

        Ok(answered.iter().filter_map(Artist::from_wire).collect())
    }

    /// Add an artist to the account's liked artists.
    pub async fn like_artist(&self, id: u64) -> Result<(), Error> {
        self.set_artist_reaction(id, Reaction::Like, Toggle::Add)
            .await
    }

    /// Remove an artist from the account's liked artists.
    pub async fn unlike_artist(&self, id: u64) -> Result<(), Error> {
        self.set_artist_reaction(id, Reaction::Like, Toggle::Remove)
            .await
    }

    /// Dislike an artist, so that the service stops recommending them.
    pub async fn dislike_artist(&self, id: u64) -> Result<(), Error> {
        self.set_artist_reaction(id, Reaction::Dislike, Toggle::Add)
            .await
    }

    /// Remove a dislike from an artist.
    pub async fn undislike_artist(&self, id: u64) -> Result<(), Error> {
        self.set_artist_reaction(id, Reaction::Dislike, Toggle::Remove)
            .await
    }

    async fn set_artist_reaction(
        &self,
        id: u64,
        reaction: Reaction,
        toggle: Toggle,
    ) -> Result<(), Error> {
        let request = self
            .endpoints
            .set_artist_reaction(self.account_uid()?, id, reaction, toggle);

        self.submit(request, "the artist reaction").await
    }

    /// Add an album to the account's liked albums.
    pub async fn like_album(&self, id: u64) -> Result<(), Error> {
        self.set_liked(LikeTarget::Album(id), Toggle::Add).await
    }

    /// Remove an album from the account's liked albums.
    pub async fn unlike_album(&self, id: u64) -> Result<(), Error> {
        self.set_liked(LikeTarget::Album(id), Toggle::Remove).await
    }

    /// Add a playlist to the account's liked playlists.
    pub async fn like_playlist(&self, id: PlaylistId) -> Result<(), Error> {
        self.set_liked(LikeTarget::Playlist(id), Toggle::Add).await
    }

    /// Remove a playlist from the account's liked playlists.
    pub async fn unlike_playlist(&self, id: PlaylistId) -> Result<(), Error> {
        self.set_liked(LikeTarget::Playlist(id), Toggle::Remove)
            .await
    }

    async fn set_liked(&self, target: LikeTarget, toggle: Toggle) -> Result<(), Error> {
        let request = self
            .endpoints
            .set_liked(self.account_uid()?, target, toggle);

        self.submit(request, "the like").await
    }
}
