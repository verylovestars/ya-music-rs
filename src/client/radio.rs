//! "Моя волна", other stations, and radio sessions.

use jiff::Timestamp;
use reqwest::RequestBuilder;
use serde_json::json;

use super::Client;
use crate::error::Error;
use crate::runtime::run_on_runtime;
use crate::station::{
    RadioSession, SessionTracks, Station, StationEntry, StationId, StationSettings,
};
use crate::wave::{StationTracks, WaveBatch, WaveFeedback};

impl Client {
    /// One batch of "Моя волна", continuing after `last_track_id` when given.
    ///
    /// `last_track_id` is the last track the listener already has.
    pub async fn wave_batch(&self, last_track_id: Option<&str>) -> Result<WaveBatch, Error> {
        self.station_batch(&StationId::my_wave(), last_track_id)
            .await
    }

    /// Tell the service what the listener did in "Моя волна".
    pub async fn send_wave_feedback(&self, feedback: &WaveFeedback) -> Result<(), Error> {
        self.send_station_feedback(&StationId::my_wave(), feedback)
            .await
    }

    /// Every station the service lists: genres, moods, activities and more. Works
    /// without a token.
    pub async fn stations(&self) -> Result<Vec<Station>, Error> {
        let entries: Vec<StationEntry> = self
            .fetch(self.endpoints.stations(), "the stations")
            .await?;

        Ok(entries
            .iter()
            .filter_map(StationEntry::to_station)
            .collect())
    }

    /// One station. Works without a token.
    pub async fn station(&self, id: &StationId) -> Result<Station, Error> {
        let entries: Vec<StationEntry> = self
            .fetch(self.endpoints.station(id), "the station")
            .await?;

        entries
            .iter()
            .find_map(StationEntry::to_station)
            .ok_or_else(|| Error::NotFound(format!("station {id}")))
    }

    /// One batch of a station's tracks, continuing after `last_track_id` when given.
    ///
    /// [`Client::start_radio`] is the newer way to listen, and can mix several seeds.
    pub async fn station_batch(
        &self,
        id: &StationId,
        last_track_id: Option<&str>,
    ) -> Result<WaveBatch, Error> {
        self.require_token()?;

        let request = self.endpoints.station_tracks(id, last_track_id);
        let station: StationTracks = self.fetch(request, "the station's tracks").await?;

        Ok(station.into_batch())
    }

    /// Tell the service what the listener did on a station.
    pub async fn send_station_feedback(
        &self,
        id: &StationId,
        feedback: &WaveFeedback,
    ) -> Result<(), Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .station_feedback(id, feedback.batch_id())
            .json(&feedback.to_body(id, Timestamp::now()));

        self.report(request).await
    }

    /// Keep these settings for a station, for this account.
    pub async fn set_station_settings(
        &self,
        id: &StationId,
        settings: StationSettings,
    ) -> Result<(), Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .station_settings(id)
            .json(&settings.to_body());

        self.submit(request, "the station settings").await
    }

    /// Start a radio session from one or more seeds, and get its first tracks.
    ///
    /// Seeds combine: "Моя волна" with [`StationSettings::seeds`] is "Моя волна" in
    /// that mood.
    pub async fn start_radio(&self, seeds: &[StationId]) -> Result<RadioSession, Error> {
        self.require_token()?;
        if seeds.is_empty() {
            return Err(Error::InvalidArgument("a radio session needs a seed"));
        }

        let seeds: Vec<String> = seeds.iter().map(ToString::to_string).collect();
        let request = self
            .endpoints
            .new_radio_session()
            .json(&json!({ "seeds": seeds, "includeTracksInResponse": true }));
        let answer: SessionTracks = self.fetch(request, "the radio session").await?;

        answer.into_session()
    }

    /// The next tracks of a radio session. `played` names the tracks the listener
    /// already has, so that they do not repeat.
    ///
    /// Fails with [`Error::NotFound`] when the session is over: start a new one.
    pub async fn radio_batch(
        &self,
        session_id: &str,
        played: &[String],
    ) -> Result<WaveBatch, Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .radio_session_tracks(session_id)
            .json(&json!({ "queue": played }));
        let answer: SessionTracks = self.fetch(request, "the radio session").await?;

        answer.into_batch()
    }

    /// Tell the service what the listener did in a radio session. The next batch
    /// depends on it.
    pub async fn send_radio_feedback(
        &self,
        session_id: &str,
        feedback: &WaveFeedback,
    ) -> Result<(), Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .radio_session_feedback(session_id)
            .json(&feedback.to_session_body(Timestamp::now()));

        self.report(request).await
    }

    /// Send feedback, whose answer is not worth reading.
    async fn report(&self, request: RequestBuilder) -> Result<(), Error> {
        run_on_runtime(async move {
            request.send().await?.error_for_status()?;

            Ok(())
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::AccessToken;

    #[tokio::test]
    async fn radio_needs_a_token_and_a_seed() {
        let anonymous = Client::anonymous().expect("built");
        assert!(matches!(
            anonymous.start_radio(&[StationId::my_wave()]).await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            anonymous.radio_batch("s", &[]).await,
            Err(Error::AccountRequired)
        ));

        let client = Client::authenticated(&AccessToken::new("a-token")).expect("built");
        assert!(matches!(
            client.start_radio(&[]).await,
            Err(Error::InvalidArgument(_))
        ));
    }
}
