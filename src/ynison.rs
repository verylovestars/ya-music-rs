//! Ynison: what plays on the account's devices, and a remote control for it.
//!
//! [`Remote`] joins the account's session as a remote control. It never plays, so it
//! does not take playback over from another device.
//!
//! ```no_run
//! # async fn example(token: ya_music::AccessToken) -> Result<(), ya_music::Error> {
//! use ya_music::ynison::{Remote, RemoteOptions};
//!
//! let mut remote = Remote::connect(&token, RemoteOptions::new("My player")).await?;
//! if let Some(track) = remote.state().current() {
//!     println!("{}", track.title);
//! }
//!
//! remote.pause().await?;
//! let state = remote.changed().await?;
//! println!("paused: {}", state.paused);
//! # Ok(())
//! # }
//! ```

mod connection;
mod message;
mod state;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot, watch};

use self::connection::{Connector, Status};
use self::message::Playback;
use self::state::Frame;
pub use self::state::{Device, Playable, State};
use crate::error::Error;
use crate::runtime::{run_on_runtime, spawn};
use crate::token::AccessToken;

/// How long [`Remote::connect`] waits for the first state.
const FIRST_STATE_TIMEOUT: Duration = Duration::from_secs(15);

/// How this remote control presents itself.
#[derive(Debug, Clone)]
#[must_use]
pub struct RemoteOptions {
    title: String,
    device_id: Option<String>,
    proxy: Option<reqwest::Proxy>,
}

impl RemoteOptions {
    /// `title` is the name other devices show.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            device_id: None,
            proxy: None,
        }
    }

    /// Use this device id. By default it is derived from the token and the title, so
    /// that it stays the same between runs.
    ///
    /// Only one live connection can use an id. A newer one ends the older one.
    pub fn device_id(mut self, id: impl Into<String>) -> Self {
        self.device_id = Some(id.into());
        self
    }

    /// Connect through this proxy.
    pub fn proxy(mut self, proxy: reqwest::Proxy) -> Self {
        self.proxy = Some(proxy);
        self
    }
}

/// Twelve hex digits, as the service's own clients use.
fn derived_device_id(token: &AccessToken, title: &str) -> String {
    use std::fmt::Write as _;

    let digest = Sha256::digest(format!("ya-music:{title}:{}", token.expose()));
    digest.iter().take(6).fold(String::new(), |mut id, byte| {
        // Writing to a `String` cannot fail.
        let _ = write!(id, "{byte:02x}");
        id
    })
}

/// A message to send, and where to say whether it was.
struct Outgoing {
    body: String,
    sent: oneshot::Sender<Result<(), Error>>,
}

/// A live remote control for the account's devices.
///
/// Reconnects by itself. Dropping it disconnects.
///
/// A control method returns once its request is sent. The state changes when the
/// device follows it: see [`Remote::changed`].
pub struct Remote {
    device_id: String,
    outgoing: mpsc::Sender<Outgoing>,
    status: watch::Receiver<Status>,
    /// The number of the last state that [`Remote::changed`] or `connect` returned.
    seen: u64,
}

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Remote")
            .field("device_id", &self.device_id)
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

impl Remote {
    /// Connect, and wait for the first state.
    ///
    /// Without the `bundled-runtime` feature, call this inside a tokio runtime with
    /// time and IO enabled.
    pub async fn connect(token: &AccessToken, options: RemoteOptions) -> Result<Self, Error> {
        let device_id = options
            .device_id
            .unwrap_or_else(|| derived_device_id(token, &options.title));
        let connector = Connector::new(token, device_id, options.title, options.proxy)?;

        Self::connect_with(connector).await
    }

    async fn connect_with(connector: Connector) -> Result<Self, Error> {
        let (outgoing, requests) = mpsc::channel(8);
        let (publish, status) = watch::channel(Status::default());
        let device_id = connector.device_id().to_owned();

        let mut remote = Self {
            device_id,
            outgoing,
            status,
            seen: 0,
        };

        run_on_runtime(async move {
            spawn(connection::run(connector, requests, publish))?;

            let first = tokio::time::timeout(FIRST_STATE_TIMEOUT, remote.changed()).await;
            match first {
                Ok(state) => state.map(|_| remote),
                Err(_) => Err(Error::Disconnected(
                    remote
                        .last_error()
                        .unwrap_or_else(|| "no state arrived in time".to_owned()),
                )),
            }
        })
        .await?
    }

    /// The device id of this remote control.
    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// Whether the connection is up. While it is not, the state can be out of date,
    /// and the control methods fail.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.status.borrow().connected
    }

    /// The last thing that went wrong, such as a request the service refused.
    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.status.borrow().last_error.clone()
    }

    /// The latest state.
    #[must_use]
    pub fn state(&self) -> State {
        self.status
            .borrow()
            .frame
            .as_ref()
            .map(|frame| frame.to_state())
            .unwrap_or_default()
    }

    /// Wait for a state newer than the last one this returned. States that arrive in
    /// between are skipped.
    ///
    /// Fails when the connection ended for good: with [`Error::InvalidCredentials`]
    /// for a rejected token, else with [`Error::Disconnected`]. A lost connection is
    /// restored, and does not fail this.
    pub async fn changed(&mut self) -> Result<State, Error> {
        loop {
            {
                let status = self.status.borrow_and_update();
                if status.number > self.seen
                    && let Some(frame) = &status.frame
                {
                    self.seen = status.number;
                    return Ok(frame.to_state());
                }
                if let Some(ending) = &status.ending {
                    return Err(ending.to_error());
                }
            }

            self.status.changed().await.map_err(|_| stopped())?;
        }
    }

    /// Pause the active device.
    pub async fn pause(&self) -> Result<(), Error> {
        self.set_playback(Playback::Paused).await
    }

    /// Resume the active device.
    pub async fn resume(&self) -> Result<(), Error> {
        self.set_playback(Playback::Playing).await
    }

    async fn set_playback(&self, playback: Playback) -> Result<(), Error> {
        let frame = self.live_frame()?;
        frame.require_active_device()?;

        self.send(message::set_playback(&self.device_id, &frame, playback))
            .await
    }

    /// Go to the next track of the queue, in shuffled order when shuffling.
    ///
    /// Fails with [`Error::NotFound`] on the last one.
    pub async fn next_track(&self) -> Result<(), Error> {
        self.go_to(self.live_frame()?, 1).await
    }

    /// Go to the previous track of the queue, in shuffled order when shuffling.
    ///
    /// Fails with [`Error::NotFound`] on the first one.
    pub async fn previous_track(&self) -> Result<(), Error> {
        self.go_to(self.live_frame()?, -1).await
    }

    async fn go_to(&self, frame: Arc<Frame>, step: isize) -> Result<(), Error> {
        frame.require_active_device()?;
        let index = frame
            .neighbour(step)
            .ok_or_else(|| Error::NotFound("a track in that direction".to_owned()))?;

        self.send(message::go_to(&self.device_id, &frame, index))
            .await
    }

    /// Set the volume of the active device, from 0.0 to 1.0.
    pub async fn set_volume(&self, volume: f64) -> Result<(), Error> {
        let target = self.live_frame()?.require_active_device()?;

        self.set_device_volume(&target, volume).await
    }

    /// Set the volume of any device, from 0.0 to 1.0.
    pub async fn set_device_volume(&self, device_id: &str, volume: f64) -> Result<(), Error> {
        if !(0.0..=1.0).contains(&volume) {
            return Err(Error::InvalidArgument("a volume is from 0.0 to 1.0"));
        }
        self.live_frame()?;

        self.send(message::set_volume(&self.device_id, device_id, volume))
            .await
    }

    /// The latest state, which a request is based on, while the connection is up.
    fn live_frame(&self) -> Result<Arc<Frame>, Error> {
        let status = self.status.borrow();
        if let Some(ending) = &status.ending {
            return Err(ending.to_error());
        }

        status
            .frame
            .clone()
            .filter(|_| status.connected)
            .ok_or_else(|| Error::Disconnected("reconnecting".to_owned()))
    }

    async fn send(&self, body: String) -> Result<(), Error> {
        let (sent, answer) = oneshot::channel();
        self.outgoing
            .send(Outgoing { body, sent })
            .await
            .map_err(|_| stopped())?;

        answer.await.map_err(|_| stopped())?
    }
}

fn stopped() -> Error {
    Error::Disconnected("the connection was lost".to_owned())
}

#[cfg(test)]
mod tests;
