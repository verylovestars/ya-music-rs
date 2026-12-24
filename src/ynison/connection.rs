//! The connection to Ynison: handshake, keep-alive and reconnecting.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{
    AUTHORIZATION, CONNECTION, HeaderMap, HeaderValue, ORIGIN, SEC_WEBSOCKET_ACCEPT,
    SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_PROTOCOL, SEC_WEBSOCKET_VERSION, UPGRADE,
};
use reqwest::{StatusCode, Url};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::client::generate_key;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;
use tokio_tungstenite::tungstenite::{self, Message};

use super::state::{Frame, integer, with_snake_case_keys};
use super::{Outgoing, message};
use crate::error::Error;
use crate::token::AccessToken;

const REDIRECT_HOST: &str = "ynison.music.yandex.ru";
const REDIRECT_PATH: &str = "redirector.YnisonRedirectService/GetRedirectToYnison";
const STATE_PATH: &str = "ynison_state.YnisonStateService/PutYnisonState";

/// The service refuses a connection that does not come from its own site.
const SITE: &str = "https://music.yandex.ru";

/// How long one handshake, or the answer of the redirect service, may take.
const STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// Used when the service does not state how to keep the connection alive.
const DEFAULT_KEEP_ALIVE: Duration = Duration::from_secs(20);

/// How long to wait before each attempt to reconnect. The last one repeats.
const BACKOFF: [Duration; 4] = [
    Duration::from_millis(250),
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];

/// The error code for a connection that a newer one with the same device id replaced.
const DISPLACED: &str = "400090001";

type Socket = WebSocketStream<reqwest::Upgraded>;

/// What the connection task tells the [`super::Remote`].
#[derive(Debug, Default)]
pub(super) struct Status {
    pub(super) connected: bool,
    pub(super) frame: Option<Arc<Frame>>,
    /// Counts the frames.
    pub(super) number: u64,
    pub(super) last_error: Option<String>,
    /// Set once, when there will be no more attempts.
    pub(super) ending: Option<Ending>,
}

/// Why the connection ended for good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ending {
    Unauthorized,
    Refused(String),
}

impl Ending {
    pub(super) fn to_error(&self) -> Error {
        match self {
            Self::Unauthorized => Error::InvalidCredentials,
            Self::Refused(reason) => Error::Disconnected(reason.clone()),
        }
    }
}

/// Why one connection failed.
#[derive(Debug)]
enum Failure {
    /// Trying again could help.
    Lost(String),
    /// Trying again could not.
    Final(Ending),
}

impl From<tungstenite::Error> for Failure {
    fn from(error: tungstenite::Error) -> Self {
        Self::Lost(error.to_string())
    }
}

impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        Self::Lost(error.to_string())
    }
}

/// Where the state service is, and the ticket to enter it.
#[derive(Debug)]
struct Redirect {
    host: String,
    ticket: String,
    session_id: String,
    ping_every: Duration,
    ping_timeout: Duration,
}

impl Redirect {
    fn from_message(message: &Value) -> Option<Self> {
        let keep_alive = &message["keep_alive_params"];
        let seconds = |name: &str| {
            integer::<u64>(&keep_alive[name])
                .filter(|seconds| *seconds > 0)
                .map_or(DEFAULT_KEEP_ALIVE, Duration::from_secs)
        };

        Some(Self {
            host: message["host"].as_str().and_then(plain_host)?.to_owned(),
            ticket: message["redirect_ticket"].as_str()?.to_owned(),
            session_id: integer::<i64>(&message["session_id"])?.to_string(),
            ping_every: seconds("keep_alive_time_seconds"),
            ping_timeout: seconds("keep_alive_timeout_seconds"),
        })
    }
}

/// The host, unless it holds anything else. The token goes there, so it must not
/// smuggle in another address.
fn plain_host(host: &str) -> Option<&str> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':');

    (!host.is_empty() && host.chars().all(allowed)).then_some(host)
}

/// Opens connections.
#[derive(Debug)]
pub(super) struct Connector {
    http: reqwest::Client,
    device_id: String,
    title: String,
    scheme: &'static str,
    redirect_host: String,
}

impl Connector {
    pub(super) fn new(
        token: &AccessToken,
        device_id: String,
        title: String,
        proxy: Option<reqwest::Proxy>,
    ) -> Result<Self, Error> {
        let mut authorization = HeaderValue::from_str(&format!("OAuth {}", token.expose()))
            .map_err(|_| Error::InvalidCredentials)?;
        authorization.set_sensitive(true);

        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, authorization);
        headers.insert(ORIGIN, HeaderValue::from_static(SITE));

        // A WebSocket starts as an HTTP/1.1 request.
        let mut http = reqwest::Client::builder()
            .default_headers(headers)
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(STEP_TIMEOUT);
        if let Some(proxy) = proxy {
            http = http.proxy(proxy);
        }

        Ok(Self {
            http: http.build()?,
            device_id,
            title,
            scheme: "https",
            redirect_host: REDIRECT_HOST.to_owned(),
        })
    }

    /// Connect to a server on this machine instead.
    #[cfg(test)]
    pub(super) fn with_local_server(mut self, host: String) -> Self {
        self.scheme = "http";
        self.redirect_host = host;
        self
    }

    pub(super) fn device_id(&self) -> &str {
        &self.device_id
    }

    /// The service takes its parameters as a subprotocol, because a browser cannot
    /// set other headers.
    fn protocol(&self, redirect: Option<&Redirect>) -> String {
        let mut parameters = json!({
            "Ynison-Device-Id": self.device_id,
            // JSON inside JSON. Type 1 is a web client.
            "Ynison-Device-Info": json!({ "app_name": self.title, "type": "1" }).to_string(),
        });
        if let Some(redirect) = redirect {
            parameters["Ynison-Redirect-Ticket"] = redirect.ticket.as_str().into();
            parameters["Ynison-Session-Id"] = redirect.session_id.as_str().into();
        }

        format!(
            "Bearer, v2, {}",
            utf8_percent_encode(&parameters.to_string(), NON_ALPHANUMERIC)
        )
    }

    async fn open(
        &self,
        host: &str,
        path: &str,
        redirect: Option<&Redirect>,
    ) -> Result<Socket, Failure> {
        let url = Url::parse(&format!("{}://{host}/{path}", self.scheme))
            .map_err(|_| Failure::Lost(format!("{host} is not a host")))?;
        let key = generate_key();
        let request = self
            .http
            .get(url)
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, &key)
            .header(SEC_WEBSOCKET_PROTOCOL, self.protocol(redirect));

        let handshake = async {
            let response = request.send().await?;
            match response.status() {
                StatusCode::SWITCHING_PROTOCOLS => {}
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    return Err(Failure::Final(Ending::Unauthorized));
                }
                status => return Err(Failure::Lost(format!("the service answered {status}"))),
            }

            let accepted = response.headers().get(SEC_WEBSOCKET_ACCEPT);
            if accepted.is_none_or(|accept| accept != derive_accept_key(key.as_bytes()).as_str()) {
                return Err(Failure::Lost("the handshake was not accepted".to_owned()));
            }

            Ok(response.upgrade().await?)
        };
        let stream = timeout(STEP_TIMEOUT, handshake)
            .await
            .map_err(|_| Failure::Lost("the handshake timed out".to_owned()))??;

        Ok(WebSocketStream::from_raw_socket(stream, Role::Client, None).await)
    }

    async fn redirect(&self) -> Result<Redirect, Failure> {
        let mut socket = self.open(&self.redirect_host, REDIRECT_PATH, None).await?;

        let answer = async {
            while let Some(message) = socket.next().await {
                if let Message::Text(text) = message? {
                    let message = read(&text)?;
                    return Redirect::from_message(&message).ok_or_else(|| {
                        Failure::Lost("the redirect service named no host".to_owned())
                    });
                }
            }

            Err(Failure::Lost("the redirect service hung up".to_owned()))
        };

        timeout(STEP_TIMEOUT, answer)
            .await
            .map_err(|_| Failure::Lost("the redirect service did not answer".to_owned()))?
    }

    /// Open a connection and join the session.
    async fn join(&self) -> Result<(Socket, Redirect), Failure> {
        let redirect = self.redirect().await?;
        let mut socket = self
            .open(&redirect.host, STATE_PATH, Some(&redirect))
            .await?;
        socket
            .send(Message::text(message::join(&self.device_id, &self.title)))
            .await?;

        Ok((socket, redirect))
    }
}

/// Decode a message, or the error it reports.
fn read(text: &str) -> Result<Value, Failure> {
    let message: Value = serde_json::from_str(text)
        .map_err(|error| Failure::Lost(format!("an unreadable message: {error}")))?;
    let message = with_snake_case_keys(message);

    match message.get("error").filter(|error| error.is_object()) {
        Some(error) => Err(reported_failure(error)),
        None => Ok(message),
    }
}

fn reported_failure(error: &Value) -> Failure {
    const UNAUTHENTICATED: i64 = 16;
    const PERMISSION_DENIED: i64 = 7;

    let detail = |name: &str| {
        ["details", "extra_headers"]
            .iter()
            .map(|group| &error[*group][name])
            .find(|value| !value.is_null())
            .cloned()
            .unwrap_or_default()
    };
    let reason = error["message"]
        .as_str()
        .unwrap_or("the service reported an error")
        .to_owned();

    if matches!(
        integer(&error["grpc_code"]),
        Some(UNAUTHENTICATED | PERMISSION_DENIED)
    ) || matches!(integer(&error["http_code"]), Some(401 | 403))
    {
        Failure::Final(Ending::Unauthorized)
    } else if detail("ynison-error-code") == DISPLACED {
        Failure::Final(Ending::Refused(
            "another connection uses the same device id".to_owned(),
        ))
    } else if integer(&detail("ynison-go-away-for-seconds")).is_some_and(|wait: i64| wait > 0) {
        Failure::Final(Ending::Refused(reason))
    } else {
        Failure::Lost(reason)
    }
}

/// Keep a connection up until the [`super::Remote`] is dropped or the service refuses
/// for good.
pub(super) async fn run(
    connector: Connector,
    mut requests: mpsc::Receiver<Outgoing>,
    status: watch::Sender<Status>,
) {
    let mut attempt = 0;

    loop {
        let before = status.borrow().number;
        let failure = match serve(&connector, &mut requests, &status).await {
            Ok(()) => return,
            Err(failure) => failure,
        };
        if status.borrow().number > before {
            attempt = 0;
        }

        match failure {
            Failure::Final(ending) => {
                status.send_modify(|status| {
                    status.connected = false;
                    status.ending = Some(ending);
                });
                return;
            }
            Failure::Lost(reason) => status.send_modify(|status| {
                status.connected = false;
                status.last_error = Some(reason);
            }),
        }

        let pause = sleep(BACKOFF[attempt.min(BACKOFF.len() - 1)]);
        tokio::pin!(pause);
        attempt += 1;
        loop {
            tokio::select! {
                () = &mut pause => break,
                request = requests.recv() => match request {
                    Some(request) => refuse(request),
                    None => return,
                },
            }
        }
    }
}

/// Tell the caller that a request was based on a connection that is gone.
fn refuse(request: Outgoing) {
    // The caller may have stopped waiting.
    let _ = request.sent.send(Err(super::stopped()));
}

/// Hold one connection. `Ok` means the [`super::Remote`] was dropped.
async fn serve(
    connector: &Connector,
    requests: &mut mpsc::Receiver<Outgoing>,
    status: &watch::Sender<Status>,
) -> Result<(), Failure> {
    let (mut socket, redirect) = connector.join().await?;
    while let Ok(request) = requests.try_recv() {
        refuse(request);
    }

    let mut next_ping = Instant::now() + redirect.ping_every;
    // When to give up, unless something arrives.
    let mut deadline = next_ping + redirect.ping_timeout;

    loop {
        tokio::select! {
            incoming = socket.next() => {
                let Some(incoming) = incoming else {
                    return Err(Failure::Lost("the service hung up".to_owned()));
                };
                let incoming = incoming?;
                next_ping = Instant::now() + redirect.ping_every;
                deadline = next_ping + redirect.ping_timeout;
                if let Message::Text(text) = incoming {
                    receive(&text, status)?;
                }
            }
            request = requests.recv() => {
                let Some(request) = request else {
                    // The other side may be gone already.
                    let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
                    return Ok(());
                };
                if send(&mut socket, request).await.is_break() {
                    return Err(Failure::Lost("a request could not be sent".to_owned()));
                }
            }
            () = tokio::time::sleep_until(next_ping) => {
                socket.send(Message::Ping(Vec::new().into())).await?;
                next_ping = Instant::now() + redirect.ping_every;
            }
            () = tokio::time::sleep_until(deadline) => {
                return Err(Failure::Lost("the service stopped answering".to_owned()));
            }
        }
    }
}

async fn send(socket: &mut Socket, request: Outgoing) -> ControlFlow<()> {
    let result = socket.send(Message::text(request.body)).await;
    let flow = if result.is_ok() {
        ControlFlow::Continue(())
    } else {
        ControlFlow::Break(())
    };
    // The caller may have stopped waiting.
    let _ = request.sent.send(result.map_err(|_| super::stopped()));

    flow
}

/// Publish a state, or note an error that leaves the connection up.
fn receive(text: &str, status: &watch::Sender<Status>) -> Result<(), Failure> {
    match read(text) {
        Ok(message) => {
            if let Some(frame) = Frame::from_message(message) {
                status.send_modify(|status| {
                    status.connected = true;
                    status.frame = Some(Arc::new(frame));
                    status.number += 1;
                });
            }
        }
        Err(Failure::Lost(reason)) => {
            status.send_modify(|status| status.last_error = Some(reason));
        }
        Err(refused) => return Err(refused),
    }

    Ok(())
}
