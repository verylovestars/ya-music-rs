//! Lyrics, similar tracks, artist pages, suggestions and playlist editing against the
//! real service.
//!
//! Ignored by default: needs the network, and some tests a token in `YM_TOKEN`. Run
//! with `cargo test --test live_catalog -- --ignored --nocapture`.

use ya_music::{AccessToken, Client, LyricsFormat, PlaylistVisibility, StreamQuality};

/// "Clint Eastwood" by Gorillaz.
const TRACK: &str = "20599729";

fn authenticated() -> Option<Client> {
    let token = std::env::var("YM_TOKEN").map(AccessToken::new).ok()?;
    Client::authenticated(&token).ok()
}

#[tokio::test]
#[ignore = "needs the network"]
async fn similar_tracks_and_suggestions_need_no_token() {
    let client = Client::anonymous().expect("client");

    let similar = client.similar_tracks(TRACK).await.expect("similar tracks");
    println!("similar: {}", similar.len());
    assert!(similar.iter().all(|track| track.id != TRACK));

    let suggestions = client
        .search_suggestions("gorill")
        .await
        .expect("suggestions");
    println!("suggestions: {suggestions:?}");
    assert!(!suggestions.is_empty());
}

#[tokio::test]
#[ignore = "needs the network"]
async fn an_artist_has_pages_of_tracks_and_albums() {
    let client = Client::anonymous().expect("client");
    // Gorillaz.
    let artist = 41126;

    let tracks = client.artist_tracks(artist, 0).await.expect("tracks");
    println!("tracks: {} of {}", tracks.items.len(), tracks.total);
    assert!(!tracks.items.is_empty());
    assert!(tracks.has_next());

    let albums = client.artist_albums(artist, 0).await.expect("albums");
    println!("albums: {} of {}", albums.items.len(), albums.total);
    assert!(!albums.items.is_empty());
}

#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn lyrics_come_in_both_formats() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    for format in [LyricsFormat::Text, LyricsFormat::Lrc] {
        let lyrics = client.lyrics(TRACK, format).await.expect("lyrics");
        println!("{format:?}: {} bytes, writers {:?}", lyrics.text.len(), lyrics.writers);
        assert!(!lyrics.text.is_empty());
    }
}

#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn lossless_resolves_a_stream() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let stream = client
        .stream_source(TRACK, StreamQuality::Lossless)
        .await
        .expect("a stream");
    println!("codec={} bitrate={}", stream.codec, stream.bitrate_kbps);
    assert!(stream.file_extension().is_some());
}

/// Creates a playlist, edits it, and deletes it.
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN; writes to the account"]
async fn a_playlist_can_be_edited_and_deleted() {
    let Some(client) = authenticated() else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };
    client.account().await.expect("account");

    let created = client
        .create_playlist("ya-music live test")
        .await
        .expect("created");
    let id = created.id;

    let result = async {
        let renamed = client.rename_playlist(id, "ya-music live test 2").await?;
        assert_eq!(renamed.title, "ya-music live test 2");

        client
            .set_playlist_visibility(id, PlaylistVisibility::Private)
            .await?;

        let tracks = [TRACK.to_owned(), "33311009".to_owned()];
        let added = client.add_playlist_tracks(id, &tracks).await?;
        assert_eq!(added.track_count, Some(2));

        let removed = client.remove_playlist_tracks(id, &tracks[..1]).await?;
        assert_eq!(removed.track_count, Some(1));

        Ok::<_, ya_music::Error>(())
    }
    .await;

    client.delete_playlist(id).await.expect("deleted");
    result.expect("edits succeed");
}
