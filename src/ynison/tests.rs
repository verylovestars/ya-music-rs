use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

use super::*;

type ServerSocket = WebSocketStream<TcpStream>;

/// Three tracks, the first one playing.
fn sample_state() -> Value {
    json!({
        "player_state": {
            "status": {
                "progress_ms": "1000", "duration_ms": "200000", "paused": true,
                "playback_speed": 1.0,
                "version": { "device_id": "player", "version": "1", "timestamp_ms": "0" },
            },
            "player_queue": {
                "entity_id": "e", "entity_type": "PLAYLIST", "current_playable_index": 0,
                "playable_list": [
                    { "playable_id": "10", "playable_type": "TRACK", "title": "A" },
                    { "playable_id": "11", "playable_type": "TRACK", "title": "B" },
                    { "playable_id": "12", "playable_type": "TRACK", "title": "C" },
                ],
                "some_new_field": 7,
            },
            "player_queue_inject_optional": { "playable": {} },
        },
        "devices": [{
            "info": { "device_id": "player", "title": "Speaker", "type": "SMART_SPEAKER" },
            "capabilities": { "can_be_player": true },
            "volume_info": { "volume": 0.5 },
        }],
        "active_device_id_optional": "player",
    })
}

fn frame(value: Value) -> Frame {
    Frame::from_message(value).expect("a state")
}

struct Server {
    listener: TcpListener,
    host: String,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let host = listener.local_addr().expect("an address").to_string();

        Self { listener, host }
    }

    fn connector(&self) -> Connector {
        Connector::new(
            &AccessToken::new("a-token"),
            "me".to_owned(),
            "Пульт".to_owned(),
            None,
        )
        .expect("built")
        .with_local_server(self.host.clone())
    }

    async fn accept(&self) -> ServerSocket {
        let (stream, _) = self.listener.accept().await.expect("a connection");
        accept_async(stream).await.expect("a handshake")
    }

    /// Answer the redirect request, then accept the state connection and its first
    /// message.
    async fn accept_remote(&self) -> (ServerSocket, Value) {
        let mut redirect = self.accept().await;
        send(
            &mut redirect,
            &json!({ "host": self.host, "redirect_ticket": "t", "session_id": "5" }),
        )
        .await;

        let mut socket = self.accept().await;
        let joined = receive(&mut socket).await;

        (socket, joined)
    }
}

async fn send(socket: &mut ServerSocket, value: &Value) {
    socket
        .send(Message::text(value.to_string()))
        .await
        .expect("sent");
}

async fn receive(socket: &mut ServerSocket) -> Value {
    loop {
        if let Message::Text(text) = socket.next().await.expect("open").expect("readable") {
            return serde_json::from_str(&text).expect("JSON");
        }
    }
}

#[tokio::test]
async fn a_remote_joins_reads_and_controls() {
    let server = Server::start().await;
    let connector = server.connector();

    let (remote, (mut socket, joined)) = tokio::join!(Remote::connect_with(connector), async {
        let (mut socket, joined) = server.accept_remote().await;
        send(&mut socket, &sample_state()).await;
        (socket, joined)
    });
    let mut remote = remote.expect("connected");

    let device = &joined["update_full_state"]["device"];
    assert_eq!(device["info"]["device_id"], "me");
    assert_eq!(device["info"]["title"], "Пульт");
    assert_eq!(device["capabilities"]["can_be_player"], false);

    let state = remote.state();
    assert!(remote.is_connected());
    assert_eq!(state.current().map(|track| track.title.as_str()), Some("A"));
    assert_eq!(
        state.active_device().map(|device| device.title.as_str()),
        Some("Speaker")
    );
    assert_eq!(state.position(), Duration::from_secs(1));

    remote.resume().await.expect("sent");
    let resumed = receive(&mut socket).await;
    let status = &resumed["update_playing_status"]["playing_status"];
    assert_eq!(status["paused"], false);
    assert_eq!(status["progress_ms"], "1000");
    assert_eq!(status["version"]["device_id"], "me");

    remote.next_track().await.expect("sent");
    let moved = receive(&mut socket).await;
    let player = &moved["update_player_state"]["player_state"];
    assert_eq!(player["player_queue"]["current_playable_index"], 1);
    assert_eq!(
        player["player_queue"]["some_new_field"], 7,
        "an unknown field was lost"
    );
    assert_eq!(player["status"]["progress_ms"], "0");
    assert!(player.get("player_queue_inject_optional").is_none());

    assert!(matches!(
        remote.previous_track().await,
        Err(Error::NotFound(_))
    ));

    remote.set_volume(0.25).await.expect("sent");
    let volume = receive(&mut socket).await;
    assert_eq!(volume["update_volume_info"]["device_id"], "player");
    assert_eq!(volume["update_volume_info"]["volume_info"]["volume"], 0.25);
    assert!(matches!(
        remote.set_volume(f64::NAN).await,
        Err(Error::InvalidArgument(_))
    ));

    // A refused request leaves the connection up.
    send(
        &mut socket,
        &json!({ "error": { "message": "bad request", "http_code": 400 } }),
    )
    .await;
    let mut next = sample_state();
    next["player_state"]["player_queue"]["current_playable_index"] = 2.into();
    send(&mut socket, &next).await;
    let state = remote.changed().await.expect("a state");
    assert_eq!(state.current().map(|track| track.id.as_str()), Some("12"));
    assert_eq!(remote.last_error().as_deref(), Some("bad request"));
}

#[tokio::test]
async fn a_lost_connection_is_restored() {
    let server = Server::start().await;
    let connector = server.connector();

    let (remote, ()) = tokio::join!(Remote::connect_with(connector), async {
        let (mut socket, _) = server.accept_remote().await;
        send(&mut socket, &sample_state()).await;
        // Dropping the socket cuts the connection.
    });
    let mut remote = remote.expect("connected");

    let (state, _socket) = tokio::join!(remote.changed(), async {
        let (mut socket, _) = server.accept_remote().await;
        send(&mut socket, &sample_state()).await;
        socket
    });

    assert!(state.is_ok());
    assert!(remote.is_connected());
}

#[tokio::test]
async fn a_displaced_remote_does_not_come_back() {
    let server = Server::start().await;
    let connector = server.connector();

    let (remote, _socket) = tokio::join!(Remote::connect_with(connector), async {
        let (mut socket, _) = server.accept_remote().await;
        send(&mut socket, &sample_state()).await;
        send(
            &mut socket,
            &json!({ "error": {
                "message": "dislocated", "grpc_code": 9, "http_code": 400,
                "details": { "ynison-error-code": "400090001" },
            }}),
        )
        .await;
        socket
    });
    let mut remote = remote.expect("connected");

    assert!(matches!(
        remote.changed().await,
        Err(Error::Disconnected(reason)) if reason.contains("device id")
    ));
    assert!(matches!(remote.pause().await, Err(Error::Disconnected(_))));
}

#[tokio::test]
async fn a_rejected_token_ends_the_connection() {
    let server = Server::start().await;
    let connector = server.connector();

    let (remote, _socket) = tokio::join!(Remote::connect_with(connector), async {
        let mut redirect = server.accept().await;
        send(
            &mut redirect,
            &json!({ "error": { "message": "UNAUTHENTICATED", "grpc_code": 16 } }),
        )
        .await;
        redirect
    });

    assert!(matches!(remote, Err(Error::InvalidCredentials)));
}

#[tokio::test]
async fn dropping_the_remote_closes_the_connection() {
    let server = Server::start().await;
    let connector = server.connector();

    let (remote, mut socket) = tokio::join!(Remote::connect_with(connector), async {
        let (mut socket, _) = server.accept_remote().await;
        send(&mut socket, &sample_state()).await;
        socket
    });
    drop(remote.expect("connected"));

    assert!(matches!(
        socket.next().await,
        Some(Ok(Message::Close(_))) | None
    ));
}

#[test]
fn a_shuffled_queue_is_walked_in_its_order() {
    let mut value = sample_state();
    value["player_state"]["player_queue"]["shuffle_optional"] =
        json!({ "playable_indices": [2, 0, 1] });
    let shuffled = frame(value.clone());
    assert_eq!(shuffled.neighbour(1), Some(1));
    assert_eq!(shuffled.neighbour(-1), Some(2));

    value["player_state"]["player_queue"]["shuffle_optional"] = json!({ "playable_indices": [2] });
    let outdated = frame(value);
    assert_eq!(outdated.neighbour(1), Some(1));
    assert_eq!(outdated.neighbour(-1), None);
}

#[test]
fn an_empty_queue_has_no_current_track() {
    let state = frame(json!({ "player_state": {
        "player_queue": { "current_playable_index": -1, "playable_list": [] }
    }}))
    .to_state();

    assert_eq!(state.current(), None);
    assert_eq!(state.active_device(), None);
}

#[test]
fn progress_moves_only_while_playing_and_stops_at_the_end() {
    let progress = |paused: Value| {
        let mut value = sample_state();
        let status = &mut value["player_state"]["status"];
        status["paused"] = paused;
        status["version"]["timestamp_ms"] = "5000".into();
        frame(value).progress()
    };

    assert_eq!(progress(true.into()).at(9_000), 1_000);
    assert_eq!(progress(false.into()).at(9_000), 5_000);
    assert_eq!(progress(false.into()).at(1_000), 1_000, "a clock behind");
    assert_eq!(progress(false.into()).at(9_000_000), 200_000);
}

#[test]
fn camel_case_keys_are_read_too() {
    let value = state::with_snake_case_keys(json!({
        "playerState": { "playerQueue": { "playableList": [{ "playableId": "1" }] } },
        "activeDeviceIdOptional": "d",
    }));
    let state = frame(value).to_state();

    assert_eq!(state.current().map(|track| track.id.as_str()), Some("1"));
    assert_eq!(state.active_device_id.as_deref(), Some("d"));
}

#[test]
fn the_default_device_id_is_stable_and_hides_the_token() {
    let token = AccessToken::new("a-token");
    let id = derived_device_id(&token, "x");

    assert_eq!(id.len(), 12);
    assert_eq!(id, derived_device_id(&token, "x"));
    assert_ne!(id, derived_device_id(&token, "y"));
}

/// Checks the handshake and the error format against the real service.
#[tokio::test]
#[ignore = "needs the network"]
async fn the_service_rejects_a_made_up_token() {
    let result =
        Remote::connect(&AccessToken::new("made-up"), RemoteOptions::new("ya-music")).await;

    println!("{result:?}");
    assert!(matches!(result, Err(Error::InvalidCredentials)));
}
