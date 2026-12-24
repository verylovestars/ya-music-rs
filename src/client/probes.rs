//! Prints what the real service answers. Every probe is ignored by default and needs
//! a token in `YM_TOKEN`.

use serde_json::Value;

use super::*;
use crate::cover::{CoverSize, cover_url, fetch_cover};
use crate::endpoints::fetch_json;
use crate::stream::{DownloadInfo, FileInfoResult};

/// Prints the shape of the library endpoints' answers, not their content.
/// Read-only.
///
/// `cargo test probe_what_the_library_endpoints_answer -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn probe_what_the_library_endpoints_answer() {
    let Some(token) = AccessToken::from_env().expect("the environment is readable") else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let client = Client::authenticated(&token).expect("a token builds a client");
    if let Err(error) = client.account().await {
        println!("skipped: account status failed: {error}");
        return;
    }
    let Ok(uid) = client.account_uid() else {
        println!("skipped: account status answered no uid");
        return;
    };

    let candidates = [
        (
            "liked albums (rich)",
            format!("users/{uid}/likes/albums?rich=true"),
        ),
        ("liked albums", format!("users/{uid}/likes/albums")),
        ("liked playlists", format!("users/{uid}/likes/playlists")),
        ("own playlists", format!("users/{uid}/playlists/list")),
        ("collection sync", "collection/sync".to_string()),
        (
            "search: album",
            "search/?text=aigel&page=0&type=album&nocorrect=false".to_string(),
        ),
        (
            "search: playlist",
            "search/?text=aigel&page=0&type=playlist&nocorrect=false".to_string(),
        ),
    ];

    for (name, path) in candidates {
        println!("\n=== {name}: {path} ===");
        match run_on_runtime(fetch_json::<Value>(client.endpoints.get(&path)))
            .await
            .flatten()
        {
            Ok(body) => println!("{}", outline(&body, 0, 5)),
            Err(error) => println!("failed: {error}"),
        }
    }
}

/// Keys, kinds, and the first element of each array.
fn outline(value: &Value, depth: usize, max_depth: usize) -> String {
    let pad = "  ".repeat(depth);

    match value {
        Value::Object(map) => {
            if depth >= max_depth {
                return format!(
                    "{{{} keys: {:?}}}",
                    map.len(),
                    map.keys().collect::<Vec<_>>()
                );
            }

            std::iter::once(String::new())
                .chain(map.iter().map(|(key, value)| {
                    format!("{pad}{key}: {}", outline(value, depth + 1, max_depth))
                }))
                .collect::<Vec<_>>()
                .join("\n")
        }
        Value::Array(items) => match items.first() {
            None => "[] (empty)".to_string(),
            Some(first) => format!(
                "[{} items], first: {}",
                items.len(),
                outline(first, depth + 1, max_depth)
            ),
        },
        Value::String(text) => format!("string (len {})", text.len()),
        Value::Number(number) => format!("number ({number})"),
        Value::Bool(value) => format!("bool ({value})"),
        Value::Null => "null".to_string(),
    }
}

/// Prints what the service offers per quality tier. [`StreamQuality::tier`]
/// is based on this output.
///
/// `cargo test probe_what_the_service_offers -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn probe_what_the_service_offers() {
    let Some(token) = AccessToken::from_env().expect("the environment is readable") else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };
    let client = Client::authenticated(&token).expect("a token builds a client");
    let client = &client.endpoints;

    for tier in ["lq", "nq", "lossless"] {
        let request = client.file_info(
            "20599729",
            tier,
            crate::endpoints::CODECS,
            crate::stream::Transport::Raw,
        );

        match fetch::<FileInfoResult>(request, "the file info")
            .await
            .map(|answer| answer.download_info)
        {
            Ok(info) => println!(
                "{tier}: codec={} bitrate={} size={:?}",
                info.codec, info.bitrate, info.size
            ),
            Err(error) => println!("{tier}: {error}"),
        }
    }

    match fetch::<Vec<DownloadInfo>>(client.download_info("20599729"), "the download info").await {
        Ok(offered) => {
            for stream in offered {
                println!(
                    "download-info: codec={} bitrate={} preview={}",
                    stream.codec, stream.bitrate_in_kbps, stream.preview
                );
            }
        }
        Err(error) => println!("download-info: {error}"),
    }
}

/// Prints what the landing feed answers and whether each cover URL loads.
///
/// `cargo test probe_what_the_landing_feed_names_as_a_cover -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn probe_what_the_landing_feed_names_as_a_cover() {
    let Some(token) = AccessToken::from_env().expect("the environment is readable") else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };
    let client = Client::authenticated(&token).expect("a token builds a client");

    let entries = match client.personal_playlists().await {
        Ok(entries) => entries,
        Err(error) => {
            println!("personal_playlists -> {error}");
            return;
        }
    };
    println!("personal_playlists -> {} entries", entries.len());

    for entry in &entries {
        println!(
            "  {} {:?} subtitle={:?} cover_uri={:?}",
            entry.entity_id, entry.title, entry.description, entry.cover_uri
        );

        let Some(uri) = entry.cover_uri.as_deref() else {
            println!("    no cover named");
            continue;
        };
        let Some(url) = cover_url(uri, CoverSize::Large) else {
            println!("    {uri:?} resolves to nothing");
            continue;
        };

        match fetch_cover(&url).await {
            Ok(bytes) => println!(
                "    {url} -> {} bytes, leading {:02X?}",
                bytes.len(),
                &bytes[..bytes.len().min(4)]
            ),
            Err(error) => println!("    {url} -> {error}"),
        }
    }
}

/// Prints the size of what the collection endpoints answer. Writes the bodies to
/// `fixtures/probe_*.json`, which Git ignores.
///
/// `cargo test probe_what_the_collection_endpoints_answer -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn probe_what_the_collection_endpoints_answer() {
    let Some(token) = AccessToken::from_env().expect("the environment is readable") else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };
    let client = Client::authenticated(&token).expect("a token builds a client");
    client.account().await.expect("account status");
    let Ok(uid) = client.account_uid() else {
        println!("skipped: the account status named no uid");
        return;
    };

    let client = &client.endpoints;
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");

    let sync = capture(client.collection_sync(), "collection_sync", dir).await;

    let mut artist_id = None;
    let mut album_ids: Vec<u64> = Vec::new();
    let mut liked_playlists: Vec<(u64, Vec<u64>)> = Vec::new();

    if let Some(mut sync) = sync {
        let sections = sync["result"]["values"].take();
        println!(
            "collection_sync: sections answered = {:?}",
            sections
                .as_object()
                .map(|map| map.keys().cloned().collect::<Vec<_>>())
        );

        for (name, section) in sections.as_object().into_iter().flatten() {
            println!(
                "  {name}: {} bytes",
                serde_json::to_string(section).map_or(0, |s| s.len())
            );
        }

        artist_id = sections["likedArtists"]["values"]["liked"]
            .as_array()
            .and_then(|liked| liked.first())
            .and_then(|entry| entry["artistId"].as_u64());
        album_ids = sections["likedAlbums"]["values"]["liked"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["albumId"].as_u64())
            .take(3)
            .collect();

        for entry in sections["likedPlaylists"]["values"]["liked"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let (Some(uid), Some(kind)) = (
                entry["compositeData"]["uid"].as_u64(),
                entry["compositeData"]["kind"].as_u64(),
            ) else {
                continue;
            };

            match liked_playlists.iter_mut().find(|(owner, _)| *owner == uid) {
                Some((_, kinds)) => kinds.push(kind),
                None => liked_playlists.push((uid, vec![kind])),
            }
        }
    }

    if let Some(id) = artist_id {
        capture(client.get(&format!("artists/{id}")), "artist", dir).await;
    } else {
        println!("artist: skipped, the sync named no liked artist");
    }

    if album_ids.is_empty() {
        println!("albums: skipped, the sync named no liked album");
    } else {
        capture(client.albums(&album_ids), "albums", dir).await;
    }

    for (uid, kinds) in &liked_playlists {
        capture(
            client.playlists(*uid, kinds),
            &format!("liked_playlists_{uid}"),
            dir,
        )
        .await;
    }

    capture(client.own_playlists(uid), "own_playlists", dir).await;
}

/// Send a request, print its size and keep the body in `dir`.
async fn capture(request: reqwest::RequestBuilder, name: &str, dir: &str) -> Option<Value> {
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            println!("{name}: request failed: {error}");
            return None;
        }
    };
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    println!("{name}: status={status} bytes={}", body.len());

    if let Err(error) = tokio::fs::write(format!("{dir}/probe_{name}.json"), &body).await {
        println!("{name}: could not save the body: {error}");
    }

    match serde_json::from_str::<Value>(&body) {
        Ok(value) => Some(value),
        Err(error) => {
            println!("{name}: body is not JSON: {error}");
            None
        }
    }
}
