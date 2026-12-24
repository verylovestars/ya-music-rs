//! Reading the state the service sends.

use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;

use crate::error::Error;
use crate::wire::non_blank;

/// Something in the queue: a track, a video clip or a local file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playable {
    /// The id. For a track, [`crate::Client::track`] takes it.
    pub id: String,
    /// The kind, as the service names it, such as `TRACK` or `VIDEO_CLIP`.
    pub kind: String,
    /// The title. Empty when the service named none.
    pub title: String,
    /// The album it plays from.
    pub album_id: Option<String>,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
}

/// A device in the account's session.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// The device's id.
    pub id: String,
    /// The name to show.
    pub title: String,
    /// The kind, as the service names it, such as `WEB` or `SMART_SPEAKER`.
    pub kind: String,
    /// Whether it can play, rather than only control.
    pub can_play: bool,
    /// Whether the service has lost touch with it.
    pub is_offline: bool,
    /// The volume, from 0.0 to 1.0.
    pub volume: f64,
}

/// What plays on the account's devices.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// The queue, unshuffled.
    pub queue: Vec<Playable>,
    /// Where in `queue` the current track is. `None` when nothing is chosen.
    pub current_index: Option<usize>,
    /// Whether playback is paused.
    pub paused: bool,
    /// The current track's length, when known.
    pub duration: Option<Duration>,
    /// Every device in the session, this remote control included.
    pub devices: Vec<Device>,
    /// The id of the device that plays.
    pub active_device_id: Option<String>,
    progress: Progress,
}

impl State {
    /// The current track.
    #[must_use]
    pub fn current(&self) -> Option<&Playable> {
        self.queue.get(self.current_index?)
    }

    /// The device that plays.
    #[must_use]
    pub fn active_device(&self) -> Option<&Device> {
        let id = self.active_device_id.as_deref()?;

        self.devices.iter().find(|device| device.id == id)
    }

    /// How far into the track playback is now. Moves on while it plays, assuming the
    /// clocks of this machine and the device agree.
    #[must_use]
    pub fn position(&self) -> Duration {
        Duration::from_millis(self.progress.at(Timestamp::now().as_millisecond()))
    }
}

/// How far playback was at some time, and how fast it moves.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Progress {
    millis: u64,
    /// 0 when unknown.
    duration_millis: u64,
    /// When this was true, in Unix milliseconds. 0 when unknown.
    measured_at: i64,
    /// 0 while paused.
    speed: f64,
}

impl Progress {
    pub(super) fn at(self, now: i64) -> u64 {
        let elapsed = if self.measured_at > 0 {
            u64::try_from(now - self.measured_at).unwrap_or(0)
        } else {
            0
        };
        let moved = Duration::from_millis(elapsed).mul_f64(self.speed.clamp(0.0, 10.0));
        let millis = self.millis.saturating_add(millis(moved));

        if self.duration_millis > 0 {
            millis.min(self.duration_millis)
        } else {
            millis
        }
    }

    pub(super) const fn duration_millis(self) -> u64 {
        self.duration_millis
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// One state as the service sent it, with its keys in `snake_case`.
///
/// It is kept whole, because a request to change the track sends the state back, and
/// must not lose the fields this crate does not know.
#[derive(Debug)]
pub(super) struct Frame(Value);

impl Frame {
    /// `None` when the message is not a state.
    pub(super) fn from_message(message: Value) -> Option<Self> {
        message
            .get("player_state")
            .is_some_and(Value::is_object)
            .then_some(Self(message))
    }

    pub(super) fn player_state(&self) -> &Value {
        &self.0["player_state"]
    }

    fn queue(&self) -> &Value {
        &self.player_state()["player_queue"]
    }

    pub(super) fn progress(&self) -> Progress {
        let status = &self.player_state()["status"];
        let speed = status["playback_speed"].as_f64().unwrap_or_default();

        Progress {
            millis: integer(&status["progress_ms"]).unwrap_or_default(),
            duration_millis: integer(&status["duration_ms"]).unwrap_or_default(),
            measured_at: integer(&status["version"]["timestamp_ms"]).unwrap_or_default(),
            speed: if flag(&status["paused"]) {
                0.0
            } else if speed > 0.0 {
                speed
            } else {
                1.0
            },
        }
    }

    fn current_index(&self) -> Option<usize> {
        let index = &self.queue()["current_playable_index"];
        // The service's encoding can leave a zero out.
        let index = if index.is_null() { 0 } else { integer(index)? };

        (index < list(&self.queue()["playable_list"]).len()).then_some(index)
    }

    /// The index `step` places away from the current one in playing order.
    pub(super) fn neighbour(&self, step: isize) -> Option<usize> {
        let current = self.current_index()?;
        let len = list(&self.queue()["playable_list"]).len();
        let shuffled: Vec<usize> = list(&self.queue()["shuffle_optional"]["playable_indices"])
            .iter()
            .filter_map(integer)
            .collect();

        // An order that does not cover the queue is out of date.
        if shuffled.len() == len {
            let place = shuffled.iter().position(|index| *index == current)?;
            shuffled
                .get(place.checked_add_signed(step)?)
                .copied()
                .filter(|index| *index < len)
        } else {
            current
                .checked_add_signed(step)
                .filter(|index| *index < len)
        }
    }

    /// The id of the device that plays, or an error when none does.
    pub(super) fn require_active_device(&self) -> Result<String, Error> {
        self.to_state()
            .active_device()
            .map(|device| device.id.clone())
            .ok_or_else(|| Error::NotFound("an active device".to_owned()))
    }

    pub(super) fn to_state(&self) -> State {
        let progress = self.progress();

        State {
            // Every entry is kept, so that the index stays right.
            queue: list(&self.queue()["playable_list"])
                .iter()
                .map(playable)
                .collect(),
            current_index: self.current_index(),
            paused: flag(&self.player_state()["status"]["paused"]),
            duration: (progress.duration_millis > 0)
                .then(|| Duration::from_millis(progress.duration_millis)),
            devices: list(&self.0["devices"]).iter().filter_map(device).collect(),
            active_device_id: non_blank(self.0["active_device_id_optional"].as_str()),
            progress,
        }
    }
}

fn playable(value: &Value) -> Playable {
    Playable {
        id: text(&value["playable_id"]),
        kind: text(&value["playable_type"]),
        title: text(&value["title"]),
        album_id: non_blank(value["album_id_optional"].as_str()),
        cover_uri: non_blank(value["cover_url_optional"].as_str()),
    }
}

/// `None` when the device has no id.
fn device(value: &Value) -> Option<Device> {
    let info = &value["info"];

    Some(Device {
        id: non_blank(info["device_id"].as_str())?,
        title: text(&info["title"]),
        kind: text(&info["type"]),
        can_play: flag(&value["capabilities"]["can_be_player"]),
        is_offline: flag(&value["is_offline"]),
        volume: value["volume_info"]["volume"]
            .as_f64()
            .or_else(|| value["volume"].as_f64())
            .unwrap_or_default(),
    })
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap_or_default()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// Accept a number or, as the service writes 64-bit ones, a string.
pub(super) fn integer<T: TryFrom<i64>>(value: &Value) -> Option<T> {
    let number = value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())?;

    T::try_from(number).ok()
}

/// Write every key in `snake_case`. The service's encoding allows `camelCase` too.
pub(super) fn with_snake_case_keys(value: Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (snake_case(&key), with_snake_case_keys(value)))
                .collect(),
        ),
        Value::Array(items) => items.into_iter().map(with_snake_case_keys).collect(),
        other => other,
    }
}

fn snake_case(key: &str) -> String {
    let mut snake = String::with_capacity(key.len());
    for letter in key.chars() {
        if letter.is_ascii_uppercase() {
            snake.push('_');
        }
        snake.push(letter.to_ascii_lowercase());
    }

    snake
}
