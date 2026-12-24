//! Reads the account's Ynison session. Controls nothing.
//!
//! Ignored by default: needs the network and a token in `YM_TOKEN`. Run with
//! `cargo test --features ynison --test live_ynison -- --ignored --nocapture`.
#![cfg(feature = "ynison")]

use ya_music::AccessToken;
use ya_music::ynison::{Remote, RemoteOptions};

#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn the_session_is_readable() {
    let Some(token) = AccessToken::from_env().expect("the environment is readable") else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let remote = Remote::connect(&token, RemoteOptions::new("ya-music live test"))
        .await
        .expect("connected");
    let state = remote.state();

    println!(
        "devices: {}, queue: {}, paused: {}",
        state.devices.len(),
        state.queue.len(),
        state.paused
    );
    assert!(remote.is_connected());
    assert!(
        state
            .devices
            .iter()
            .any(|device| device.id == remote.device_id()),
        "this remote control is not in the session"
    );
}
