//! Batches and feedback of "Моя волна", other stations and radio sessions.

use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::station::StationId;
use crate::track::{Track, WireTrack};

/// One batch of "Моя волна", another station or a radio session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveBatch {
    /// The id to send back with feedback on these tracks.
    pub batch_id: String,
    /// The tracks, in playing order.
    pub tracks: Vec<Track>,
}

/// A station `tracks` response.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StationTracks {
    batch_id: String,
    sequence: Vec<StationItem>,
}

#[derive(Debug, Deserialize)]
struct StationItem {
    track: Option<WireTrack>,
}

impl StationTracks {
    pub(crate) fn into_batch(self) -> WaveBatch {
        WaveBatch {
            tracks: self
                .sequence
                .iter()
                .filter_map(|item| item.track.as_ref()?.to_track())
                .collect(),
            batch_id: self.batch_id,
        }
    }
}

/// Something the listener did in "Моя волна", on another station or in a radio
/// session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaveFeedback {
    /// The station or session was started.
    WaveStarted,
    /// A track began to play.
    TrackStarted {
        /// The track that started.
        track_id: String,
        /// The batch it came from.
        batch_id: String,
    },
    /// A track played to its end.
    TrackFinished {
        /// The track that finished.
        track_id: String,
        /// The batch it came from.
        batch_id: String,
        /// How long it played.
        played: Duration,
    },
    /// The listener left a track before its end.
    TrackSkipped {
        /// The track that was skipped.
        track_id: String,
        /// The batch it came from.
        batch_id: String,
        /// How long it played before the skip.
        played: Duration,
    },
}

/// Where in the app "Моя волна" was started.
const MY_WAVE_ORIGIN: &str = "desktop-home-rotor-wave";

/// Where in the app a station was started.
fn origin(station: &StationId) -> String {
    if *station == StationId::my_wave() {
        MY_WAVE_ORIGIN.to_owned()
    } else {
        format!("desktop-radio-{}-{}", station.kind, station.tag)
    }
}

impl WaveFeedback {
    pub(crate) fn batch_id(&self) -> Option<&str> {
        match self {
            Self::WaveStarted => None,
            Self::TrackStarted { batch_id, .. }
            | Self::TrackFinished { batch_id, .. }
            | Self::TrackSkipped { batch_id, .. } => Some(batch_id),
        }
    }

    /// The JSON body to send for a station, with `now` as its timestamp.
    pub(crate) fn to_body(&self, station: &StationId, now: DateTime<Utc>) -> Value {
        let mut body = self.to_event(now);
        if matches!(self, Self::WaveStarted) {
            body["from"] = origin(station).into();
        }

        body
    }

    /// The JSON body to send for a radio session, which names the batch in the body.
    pub(crate) fn to_session_body(&self, now: DateTime<Utc>) -> Value {
        let mut body = json!({ "event": self.to_event(now) });
        if let Some(batch_id) = self.batch_id() {
            body["batchId"] = batch_id.into();
        }

        body
    }

    fn to_event(&self, now: DateTime<Utc>) -> Value {
        let timestamp = now.to_rfc3339_opts(SecondsFormat::Millis, true);
        match self {
            Self::WaveStarted => json!({
                "type": "radioStarted",
                "timestamp": timestamp,
            }),
            Self::TrackStarted { track_id, .. } => json!({
                "type": "trackStarted",
                "timestamp": timestamp,
                "trackId": track_id,
            }),
            Self::TrackFinished {
                track_id, played, ..
            } => json!({
                "type": "trackFinished",
                "timestamp": timestamp,
                "trackId": track_id,
                "totalPlayedSeconds": played.as_secs_f64(),
            }),
            Self::TrackSkipped {
                track_id, played, ..
            } => json!({
                "type": "skip",
                "timestamp": timestamp,
                "trackId": track_id,
                "totalPlayedSeconds": played.as_secs_f64(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skip_carries_the_track_and_the_seconds_played() {
        let now = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let body = WaveFeedback::TrackSkipped {
            track_id: "42".into(),
            batch_id: "b".into(),
            played: Duration::from_millis(12_500),
        }
        .to_body(&StationId::my_wave(), now);

        assert_eq!(body["type"], "skip");
        assert_eq!(body["trackId"], "42");
        assert_eq!(body["totalPlayedSeconds"], 12.5);
        assert_eq!(body["timestamp"], "2026-01-01T00:00:00.000Z");
    }

    #[test]
    fn starting_the_wave_has_no_batch() {
        assert_eq!(WaveFeedback::WaveStarted.batch_id(), None);
    }

    #[test]
    fn a_start_names_its_origin() {
        let from = |station| WaveFeedback::WaveStarted.to_body(&station, Utc::now())["from"].take();

        assert_eq!(from(StationId::my_wave()), "desktop-home-rotor-wave");
        assert_eq!(from(StationId::genre("rock")), "desktop-radio-genre-rock");
    }

    #[test]
    fn a_session_body_wraps_the_event_and_names_the_batch() {
        let now = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let started = WaveFeedback::TrackStarted {
            track_id: "42".into(),
            batch_id: "b".into(),
        };

        assert_eq!(
            started.to_session_body(now),
            json!({
                "event": {
                    "type": "trackStarted",
                    "timestamp": "2026-01-01T00:00:00.000Z",
                    "trackId": "42",
                },
                "batchId": "b",
            })
        );
    }
}
