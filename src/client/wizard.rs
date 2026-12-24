//! The favourite-artist picker.

use reqwest::RequestBuilder;
use serde::de::IgnoredAny;

use super::Client;
use crate::endpoints::{Toggle, fetch_json};
use crate::error::Error;
use crate::runtime::run_on_runtime;
use crate::wire::Envelope;
use crate::wizard::{
    WireWizardArtists, WireWizardLikes, WizardArtists, WizardCell, WizardEntryPoint, WizardGrowth,
    WizardLikes, WizardStatus, initial_body, like_body, pick_body, similar_body,
};

impl Client {
    /// Whether the service wants the account to pick favourite artists. Needs a token.
    pub async fn wizard_status(
        &self,
        entry_point: Option<WizardEntryPoint>,
    ) -> Result<WizardStatus, Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .wizard_status(entry_point.map(WizardEntryPoint::param));

        self.fetch(request, "the wizard status").await
    }

    /// The first grid of artists to pick from. Needs a token.
    ///
    /// `genre_id` is one of [`WizardArtists::genres`], or `None` for every genre.
    /// `width` and `height` are the size of the grid, for example 9 by 9.
    pub async fn wizard_initial_artists(
        &self,
        genre_id: Option<&str>,
        width: u32,
        height: u32,
        growth: WizardGrowth,
    ) -> Result<WizardArtists, Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .wizard_initial_artists()
            .json(&initial_body(genre_id, width, height, growth));

        self.wizard_artists(request).await
    }

    /// Artists similar to those in the grid. Needs a token.
    ///
    /// `grid` holds the artists shown, and the cells to fill, which name no artist.
    /// Without a cell to fill, the answer has no artists.
    pub async fn wizard_similar_artists(
        &self,
        grid: &[WizardCell],
        genre_id: Option<&str>,
        growth: WizardGrowth,
    ) -> Result<WizardArtists, Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .wizard_similar_artists()
            .json(&similar_body(grid, genre_id, growth));

        self.wizard_artists(request).await
    }

    /// Pick an artist in the grid, and get artists similar to them. Needs a token.
    ///
    /// This likes the artist, as [`Client::wizard_like`] does. `picked` has to name an
    /// artist. `grid` is as for [`Client::wizard_similar_artists`].
    pub async fn wizard_pick_artist(
        &self,
        picked: WizardCell,
        grid: &[WizardCell],
        genre_id: Option<&str>,
        growth: WizardGrowth,
    ) -> Result<WizardArtists, Error> {
        self.require_token()?;
        if picked.artist_id.is_none() {
            return Err(Error::InvalidArgument("the picked cell needs an artist"));
        }

        let request = self
            .endpoints
            .wizard_similar_artists_by_tap()
            .json(&pick_body(picked, grid, genre_id, growth));

        self.wizard_artists(request).await
    }

    /// Pick an artist. Needs a token.
    pub async fn wizard_like(&self, artist_id: u64) -> Result<WizardLikes, Error> {
        self.set_wizard_like(artist_id, Toggle::Add).await
    }

    /// Take back the pick of an artist. Needs a token.
    pub async fn wizard_unlike(&self, artist_id: u64) -> Result<WizardLikes, Error> {
        self.set_wizard_like(artist_id, Toggle::Remove).await
    }

    /// Close the wizard without finishing it. Needs a token.
    pub async fn wizard_close(&self) -> Result<(), Error> {
        self.require_token()?;

        self.acknowledge(self.endpoints.wizard_close()).await
    }

    /// Finish the wizard. Needs a token.
    pub async fn wizard_finish(&self) -> Result<(), Error> {
        self.require_token()?;

        self.acknowledge(self.endpoints.wizard_finish()).await
    }

    async fn wizard_artists(&self, request: RequestBuilder) -> Result<WizardArtists, Error> {
        let answer: WireWizardArtists = self.fetch(request, "the wizard's artists").await?;

        Ok(answer.into_artists())
    }

    async fn set_wizard_like(&self, artist_id: u64, toggle: Toggle) -> Result<WizardLikes, Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .set_wizard_like(toggle)
            .json(&like_body(artist_id));
        let answer: WireWizardLikes = self.fetch(request, "the wizard's likes").await?;

        Ok(answer.into_likes())
    }

    /// Send a request whose answer may carry no result even on success.
    async fn acknowledge(&self, request: RequestBuilder) -> Result<(), Error> {
        run_on_runtime(async move {
            fetch_json::<Envelope<IgnoredAny>>(request)
                .await?
                .into_acknowledgement()
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::AccessToken;
    use crate::wizard::WizardPosition;

    const EMPTY: WizardCell = WizardCell {
        artist_id: None,
        position: WizardPosition { x: 0, y: 0 },
    };

    #[tokio::test]
    async fn the_wizard_needs_a_token() {
        let client = Client::anonymous().expect("built");
        let growth = WizardGrowth::Vertical;

        let refusals = [
            client.wizard_status(None).await.err(),
            client
                .wizard_initial_artists(None, 9, 9, growth)
                .await
                .err(),
            client.wizard_similar_artists(&[], None, growth).await.err(),
            client
                .wizard_pick_artist(EMPTY, &[], None, growth)
                .await
                .err(),
            client.wizard_like(1).await.err(),
            client.wizard_unlike(1).await.err(),
            client.wizard_close().await.err(),
            client.wizard_finish().await.err(),
        ];

        for refusal in refusals {
            assert!(matches!(refusal, Some(Error::AccountRequired)));
        }
    }

    #[tokio::test]
    async fn an_empty_cell_cannot_be_picked() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("built");

        assert!(matches!(
            client
                .wizard_pick_artist(EMPTY, &[], None, WizardGrowth::Vertical)
                .await,
            Err(Error::InvalidArgument(_))
        ));
    }
}
