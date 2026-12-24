//! Radio stations, their settings, and radio sessions.

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Error;
use crate::track::WireTrack;
use crate::wave::WaveBatch;
use crate::wire::non_blank;

/// Names a radio station, such as `genre:rock`.
///
/// The same names are the seeds of a radio session, where a setting such as
/// `settingDiversity:discover` is a seed too.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StationId {
    /// The kind of station, such as `genre`, `mood`, `activity` or `artist`.
    pub kind: String,
    /// The station within its kind, such as `rock`.
    pub tag: String,
}

impl StationId {
    /// A station of any kind.
    pub fn new(kind: impl Into<String>, tag: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            tag: tag.into(),
        }
    }

    /// "Моя волна".
    #[must_use]
    pub fn my_wave() -> Self {
        Self::new("user", "onyourwave")
    }

    /// A station of one genre. [`crate::Client::stations`] lists the tags.
    pub fn genre(tag: impl Into<String>) -> Self {
        Self::new("genre", tag)
    }

    /// A station of tracks like this one.
    pub fn track(id: impl Into<String>) -> Self {
        Self::new("track", id)
    }

    /// A station of music like this artist's.
    #[must_use]
    pub fn artist(id: u64) -> Self {
        Self::new("artist", id.to_string())
    }

    /// A station of music like this album.
    #[must_use]
    pub fn album(id: u64) -> Self {
        Self::new("album", id.to_string())
    }
}

/// `kind:tag`, as the service writes it.
impl fmt::Display for StationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind, self.tag)
    }
}

/// Reads `kind:tag`.
impl FromStr for StationId {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        text.split_once(':')
            .filter(|(kind, tag)| !kind.is_empty() && !tag.is_empty())
            .map(|(kind, tag)| Self::new(kind, tag))
            .ok_or(Error::InvalidArgument(
                "a station id is a kind and a tag, such as genre:rock",
            ))
    }
}

/// A radio station.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    /// Identifies the station.
    pub id: StationId,
    /// The station this one belongs under, such as the genre of a subgenre.
    pub parent_id: Option<StationId>,
    /// The name, in Russian.
    pub name: String,
    /// The unresolved icon path. Resolve it with [`crate::cover_url`].
    pub icon_uri: Option<String>,
}

/// One entry of a `rotor/stations/list` or `rotor/station/{id}/info` response.
#[derive(Debug, Deserialize)]
pub(crate) struct StationEntry {
    station: Option<WireStation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct WireStation {
    id: Option<WireStationId>,
    parent_id: Option<WireStationId>,
    name: Option<String>,
    icon: Option<WireIcon>,
}

#[derive(Debug, Deserialize)]
struct WireStationId {
    #[serde(rename = "type")]
    kind: String,
    tag: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireIcon {
    image_url: Option<String>,
}

impl From<&WireStationId> for StationId {
    fn from(id: &WireStationId) -> Self {
        Self::new(&id.kind, &id.tag)
    }
}

impl StationEntry {
    /// `None` when the id or the name is missing.
    pub(crate) fn to_station(&self) -> Option<Station> {
        let station = self.station.as_ref()?;

        Some(Station {
            id: station.id.as_ref()?.into(),
            parent_id: station.parent_id.as_ref().map(Into::into),
            name: non_blank(station.name.as_deref())?,
            icon_uri: station
                .icon
                .as_ref()
                .and_then(|icon| non_blank(icon.image_url.as_deref())),
        })
    }
}

/// The mood a station should keep to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StationMood {
    /// Any mood.
    #[default]
    Any,
    /// Energetic.
    Active,
    /// Cheerful.
    Fun,
    /// Calm.
    Calm,
    /// Sad.
    Sad,
}

/// How familiar the tracks of a station should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StationDiversity {
    /// A mix.
    #[default]
    Any,
    /// What the account already likes.
    Favorite,
    /// What the account has not heard.
    Discover,
    /// What is popular.
    Popular,
}

/// The language a station should keep to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StationLanguage {
    /// Any language.
    #[default]
    Any,
    /// Russian.
    Russian,
    /// Anything but Russian.
    NotRussian,
}

/// What a station should play.
///
/// [`crate::Client::set_station_settings`] keeps them for the account.
/// [`StationSettings::seeds`] applies them to one radio session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StationSettings {
    /// The mood.
    pub mood: StationMood,
    /// How familiar the tracks are.
    pub diversity: StationDiversity,
    /// The language.
    pub language: StationLanguage,
}

impl StationSettings {
    const fn mood_param(self) -> &'static str {
        match self.mood {
            StationMood::Any => "all",
            StationMood::Active => "active",
            StationMood::Fun => "fun",
            StationMood::Calm => "calm",
            StationMood::Sad => "sad",
        }
    }

    const fn diversity_param(self) -> &'static str {
        match self.diversity {
            StationDiversity::Any => "default",
            StationDiversity::Favorite => "favorite",
            StationDiversity::Discover => "discover",
            StationDiversity::Popular => "popular",
        }
    }

    const fn language_param(self) -> &'static str {
        match self.language {
            StationLanguage::Any => "any",
            StationLanguage::Russian => "russian",
            StationLanguage::NotRussian => "not-russian",
        }
    }

    /// The settings as seeds for [`crate::Client::start_radio`]. A setting left at
    /// its default is not among them.
    #[must_use]
    pub fn seeds(self) -> Vec<StationId> {
        let mut seeds = Vec::new();
        if self.mood != StationMood::Any {
            seeds.push(StationId::new("settingMoodEnergy", self.mood_param()));
        }
        if self.diversity != StationDiversity::Any {
            seeds.push(StationId::new("settingDiversity", self.diversity_param()));
        }
        if self.language != StationLanguage::Any {
            seeds.push(StationId::new("settingLanguage", self.language_param()));
        }

        seeds
    }

    pub(crate) fn to_body(self) -> Value {
        json!({
            "moodEnergy": self.mood_param(),
            "diversity": self.diversity_param(),
            "language": self.language_param(),
            "type": "rotor",
        })
    }
}

/// A started radio session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioSession {
    /// The id for [`crate::Client::radio_batch`] and
    /// [`crate::Client::send_radio_feedback`].
    pub id: String,
    /// The first tracks.
    pub batch: WaveBatch,
}

/// A `rotor/session/new` or `rotor/session/{id}/tracks` response. Only the first
/// names the session.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SessionTracks {
    radio_session_id: Option<String>,
    batch_id: Option<String>,
    sequence: Vec<SessionItem>,
    terminated: Option<bool>,
    unknown_session: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct SessionItem {
    track: Option<WireTrack>,
}

impl SessionTracks {
    pub(crate) fn into_session(self) -> Result<RadioSession, Error> {
        let id = non_blank(self.radio_session_id.as_deref())
            .ok_or_else(|| Error::MalformedResponse("the radio session has no id".to_owned()))?;

        Ok(RadioSession {
            id,
            batch: self.into_batch()?,
        })
    }

    pub(crate) fn into_batch(self) -> Result<WaveBatch, Error> {
        if self.terminated == Some(true) || self.unknown_session == Some(true) {
            return Err(Error::NotFound("the radio session".to_owned()));
        }

        Ok(WaveBatch {
            batch_id: self
                .batch_id
                .ok_or_else(|| Error::MalformedResponse("the radio batch has no id".to_owned()))?,
            tracks: self
                .sequence
                .iter()
                .filter_map(|item| item.track.as_ref()?.to_track())
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_reads_back_as_it_was_written() {
        let id: StationId = "genre:rock".parse().expect("a station id");

        assert_eq!(id, StationId::genre("rock"));
        assert_eq!(id.to_string(), "genre:rock");
        for broken in ["rock", ":rock", "genre:", ""] {
            assert!(broken.parse::<StationId>().is_err(), "{broken:?}");
        }
    }

    #[test]
    fn a_station_needs_an_id_and_a_name() {
        let body = r##"[
            {"station":{"id":{"type":"genre","tag":"rock"},
                "parentId":{"type":"genre","tag":"allrock"},"name":"Иностранный рок",
                "icon":{"backgroundColor":"#3779BC","imageUrl":"avatars.yandex.net/i/%%"}}},
            {"station":{"name":"Без id"}},
            {"settings":{}}]"##;
        let stations: Vec<Station> = serde_json::from_str::<Vec<StationEntry>>(body)
            .expect("decodes")
            .iter()
            .filter_map(StationEntry::to_station)
            .collect();

        assert_eq!(
            stations,
            [Station {
                id: StationId::genre("rock"),
                parent_id: Some(StationId::genre("allrock")),
                name: "Иностранный рок".to_owned(),
                icon_uri: Some("avatars.yandex.net/i/%%".to_owned()),
            }]
        );
    }

    #[test]
    fn only_chosen_settings_become_seeds() {
        assert_eq!(StationSettings::default().seeds(), []);

        let settings = StationSettings {
            diversity: StationDiversity::Discover,
            language: StationLanguage::NotRussian,
            ..StationSettings::default()
        };
        let seeds: Vec<String> = settings.seeds().iter().map(ToString::to_string).collect();
        assert_eq!(
            seeds,
            ["settingDiversity:discover", "settingLanguage:not-russian"]
        );
    }

    #[test]
    fn a_session_carries_its_first_batch() {
        let session = serde_json::from_str::<SessionTracks>(
            r#"{"radioSessionId":"s-1","batchId":"b-1","sequence":[
                {"type":"track","track":{"id":"1","title":"A"},"liked":false},{"type":"ad"}]}"#,
        )
        .expect("decodes")
        .into_session()
        .expect("a session");

        assert_eq!(session.id, "s-1");
        assert_eq!(session.batch.batch_id, "b-1");
        assert_eq!(session.batch.tracks.len(), 1);
    }

    #[test]
    fn an_ended_session_is_not_an_empty_batch() {
        for body in [
            r#"{"batchId":"b","terminated":true}"#,
            r#"{"batchId":"b","unknownSession":true}"#,
        ] {
            let answer: SessionTracks = serde_json::from_str(body).expect("decodes");
            assert!(matches!(answer.into_batch(), Err(Error::NotFound(_))));
        }
    }
}
