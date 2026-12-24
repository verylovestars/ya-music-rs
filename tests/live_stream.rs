//! Stream resolution against the real service.
//!
//! Ignored by default: needs the network, and most tests a token in `YM_TOKEN`. Run
//! with `cargo test --test live_stream -- --ignored --nocapture`.

use ya_music::{AccessToken, Client, StreamQuality, StreamSource};

/// "Clint Eastwood" by Gorillaz.
const TRACK: &str = "20599729";

fn authenticated() -> Option<Client> {
    let token = AccessToken::from_env().expect("the environment is readable")?;
    Client::authenticated(&token).ok()
}

#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn an_authenticated_session_resolves_a_playable_stream() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    for quality in [StreamQuality::Standard, StreamQuality::High] {
        let stream = client
            .stream_source(TRACK, quality)
            .await
            .expect("a stream resolves");

        println!(
            "{quality:?}: codec={} bitrate={} byte_len={:?} preview={:?}",
            stream.codec, stream.bitrate_kbps, stream.byte_len, stream.is_preview
        );

        assert!(stream.url.starts_with("https://"));
        assert!(
            stream.file_extension().is_some(),
            "the service offered {}, which this build has no demuxer for",
            stream.codec
        );
    }
}

#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn one_call_answers_metadata_access_and_stream() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let playback = client
        .playback(TRACK, StreamQuality::High)
        .await
        .expect("a playback resolves");

    println!(
        "{} by {} | access={:?} | stream={:?}",
        playback.track.title,
        playback.track.artists,
        playback.access,
        playback.stream.as_ref().map(|s| &s.codec)
    );

    assert_ne!(playback.track.title, "");
    assert!(playback.stream.is_some(), "no stream came back");
}

/// Seeking backwards needs `Range` support.
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn the_signed_url_honours_a_ranged_request() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let stream = client
        .stream_source(TRACK, StreamQuality::High)
        .await
        .expect("a stream resolves");

    let response = reqwest::Client::new()
        .get(&stream.url)
        .header("Range", "bytes=0-1023")
        .send()
        .await
        .expect("the signed URL is reachable");

    println!(
        "status={} accept-ranges={:?} content-range={:?}",
        response.status(),
        response.headers().get("accept-ranges"),
        response.headers().get("content-range"),
    );

    assert_eq!(
        response.status().as_u16(),
        206,
        "the signed URL answered {} rather than 206, so ranged seeking is unavailable",
        response.status()
    );
}

/// Downloads the start of the file and a piece from its middle, and checks that they
/// decrypt.
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn a_lossless_file_decrypts_to_audio() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };
    let has_plus = client.account().await.expect("the account").has_plus;

    let stream = client
        .stream_source(TRACK, StreamQuality::Lossless)
        .await
        .expect("a stream resolves");
    println!(
        "plus={has_plus} codec={} encrypted={}",
        stream.codec,
        stream.key.is_some()
    );
    if has_plus {
        assert!(stream.codec.starts_with("flac"), "got {}", stream.codec);
    }

    let whole = read_range(&stream, 0, 4095).await;
    let looks_right = match stream.codec.as_str() {
        "flac" => whole.starts_with(b"fLaC"),
        "mp3" => whole.starts_with(b"ID3") || whole[0] == 0xff,
        // Every MP4 file names its type here.
        _ => whole[4..8] == *b"ftyp",
    };
    assert!(looks_right, "{} starts {:02x?}", stream.codec, &whole[..16]);

    // A seek to the middle of a cipher block.
    let piece = read_range(&stream, 1003, 2047).await;
    assert_eq!(piece, whole[1003..=2047]);
}

async fn read_range(stream: &StreamSource, first: u64, last: u64) -> Vec<u8> {
    let response = reqwest::Client::new()
        .get(&stream.url)
        .header("Range", format!("bytes={first}-{last}"))
        .send()
        .await
        .expect("the signed URL is reachable");
    assert_eq!(response.status().as_u16(), 206);

    let mut data = response.bytes().await.expect("a body").to_vec();
    if let Some(key) = &stream.key {
        key.decryptor(first).decrypt(&mut data);
    }

    data
}

/// Records what the service does rather than asserting it.
#[tokio::test]
#[ignore = "needs the network"]
async fn an_anonymous_session_is_probed_rather_than_assumed() {
    let client = Client::anonymous().expect("an anonymous client is always constructible");

    match client.playback(TRACK, StreamQuality::Standard).await {
        Ok(playback) => println!(
            "anonymous: access={:?} stream={}",
            playback.access,
            playback.stream.map_or_else(
                || "none".to_string(),
                |s| format!("{} @ {}", s.codec, s.bitrate_kbps)
            )
        ),
        Err(error) => println!("anonymous: {error}"),
    }
}
