//! The requests a remote control sends.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};

use jiff::Timestamp;
use serde_json::{Value, json};

use super::state::Frame;

/// Whether the active device should play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Playback {
    Playing,
    Paused,
}

/// Unique, not cryptographically strong.
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// A random id in the form of a version 4 UUID.
fn request_id() -> String {
    let (high, low) = (random(), random());

    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        high >> 32,
        (high >> 16) & 0xffff,
        high & 0xfff,
        (low >> 48) & 0x3fff | 0x8000,
        low & 0xffff_ffff_ffff
    )
}

/// Marks a change as made by this device, now. 64-bit numbers are sent as strings.
fn version(device_id: &str) -> Value {
    json!({
        "device_id": device_id,
        "version": (random() % 1_000_000_000_000_000_000).to_string(),
        "timestamp_ms": Timestamp::now().as_millisecond().to_string(),
    })
}

fn request(kind: &str, parameters: Value) -> String {
    let mut body = json!({
        "rid": request_id(),
        "player_action_timestamp_ms": Timestamp::now().as_millisecond().to_string(),
        "activity_interception_type": "DO_NOT_INTERCEPT_BY_DEFAULT",
    });
    body[kind] = parameters;

    body.to_string()
}

/// Join the session as a remote control that cannot play, with an empty queue.
pub(super) fn join(device_id: &str, title: &str) -> String {
    let unset = json!({ "device_id": device_id, "version": "0", "timestamp_ms": "0" });

    json!({
        "update_full_state": {
            "player_state": {
                "player_queue": {
                    "current_playable_index": -1,
                    "entity_id": "",
                    "entity_type": "VARIOUS",
                    "entity_context": "BASED_ON_ENTITY_BY_DEFAULT",
                    "playable_list": [],
                    "options": { "repeat_mode": "NONE" },
                    "version": unset,
                    "from_optional": "",
                },
                "status": {
                    "progress_ms": "0",
                    "duration_ms": "0",
                    "paused": true,
                    "playback_speed": 1,
                    "version": unset,
                },
            },
            "device": {
                "capabilities": {
                    "can_be_player": false,
                    "can_be_remote_controller": true,
                    "volume_granularity": 0,
                },
                "info": {
                    "device_id": device_id,
                    "type": "WEB",
                    "title": title,
                    "app_name": "ya-music",
                },
                "volume_info": { "volume": 0 },
            },
            "is_currently_active": false,
        },
        "rid": request_id(),
        "player_action_timestamp_ms": "0",
        "activity_interception_type": "DO_NOT_INTERCEPT_BY_DEFAULT",
    })
    .to_string()
}

/// Pause or resume at the place playback has reached by now.
pub(super) fn set_playback(device_id: &str, frame: &Frame, playback: Playback) -> String {
    let progress = frame.progress();
    // The service drops a connection that states a place past the track's end, so with
    // no known end the place has to be 0.
    let place = progress
        .at(Timestamp::now().as_millisecond())
        .min(progress.duration_millis());

    let mut status = object(&frame.player_state()["status"]);
    status["paused"] = (playback == Playback::Paused).into();
    status["progress_ms"] = place.to_string().into();
    status["duration_ms"] = progress.duration_millis().to_string().into();
    status["playback_speed"] = speed(&status);
    status["version"] = version(device_id);

    request("update_playing_status", json!({ "playing_status": status }))
}

/// Move to another entry of the queue.
pub(super) fn go_to(device_id: &str, frame: &Frame, index: usize) -> String {
    let mut state = object(frame.player_state());

    // An advert or a voice reply that was playing belongs to the old track.
    if let Some(fields) = state.as_object_mut() {
        fields.remove("player_queue_inject_optional");
    }

    state["player_queue"]["current_playable_index"] = index.into();
    state["player_queue"]["version"] = version(device_id);

    let mut status = object(&state["status"]);
    status["progress_ms"] = "0".into();
    // The device fills in the new track's length.
    status["duration_ms"] = "0".into();
    status["playback_speed"] = speed(&status);
    status["version"] = version(device_id);
    state["status"] = status;

    request("update_player_state", json!({ "player_state": state }))
}

pub(super) fn set_volume(device_id: &str, target: &str, volume: f64) -> String {
    request(
        "update_volume_info",
        json!({
            "device_id": target,
            "volume_info": { "volume": volume, "version": version(device_id) },
        }),
    )
}

/// The value, or an empty object in place of anything else.
fn object(value: &Value) -> Value {
    if value.is_object() {
        value.clone()
    } else {
        json!({})
    }
}

/// The playback speed, where an absent or zero one means normal.
fn speed(status: &Value) -> Value {
    let speed = status["playback_speed"].as_f64().unwrap_or_default();

    if speed > 0.0 { speed } else { 1.0 }.into()
}
