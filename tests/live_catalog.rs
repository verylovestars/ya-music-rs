//! Lyrics, similar tracks, artist pages, suggestions and playlist editing against the
//! real service.
//!
//! Ignored by default: needs the network, and some tests a token in `YM_TOKEN`. Run
//! with `cargo test --test live_catalog -- --ignored --nocapture`.

use ya_music::{
    AccessToken, Account, Client, LyricsFormat, PlaylistVisibility, SearchScope, StationDiversity,
    StationId, StationSettings, StreamQuality, WaveFeedback, WizardCell, WizardGrowth,
    WizardPosition,
};

/// "Clint Eastwood" by Gorillaz.
const TRACK: &str = "20599729";

/// `None` when `YM_TOKEN` is not set. Panics when it is set but does not sign in, so
/// that a bad token does not pass for a signed-out session.
async fn authenticated() -> Option<(Client, Account)> {
    let Some(token) = AccessToken::from_env().expect("the environment is readable") else {
        assert!(
            std::env::var_os("YM_TOKEN").is_none(),
            "YM_TOKEN is set but empty"
        );
        return None;
    };

    let client = Client::authenticated(&token).expect("a token builds a client");
    let account = client.account().await.expect("YM_TOKEN is accepted");

    Some((client, account))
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
async fn artists_come_in_one_batch_in_the_requested_order() {
    let client = Client::anonymous().expect("client");

    // The first id is out of range and the second names nobody.
    let artists = client
        .artists(&[u64::MAX, 99_999_999, 36791, 41126])
        .await
        .expect("artists");
    let ids: Vec<u64> = artists.iter().map(|artist| artist.id).collect();
    assert_eq!(ids, [36791, 41126]);
}

#[tokio::test]
#[ignore = "needs the network"]
async fn an_artist_has_pages_of_tracks_and_albums() {
    let client = Client::anonymous().expect("client");
    // Kasta.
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
    let Some((client, _)) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    for format in [LyricsFormat::Text, LyricsFormat::Lrc] {
        let lyrics = client.lyrics(TRACK, format).await.expect("lyrics");
        println!(
            "{format:?}: {} bytes, writers {:?}",
            lyrics.text.len(),
            lyrics.writers
        );
        assert!(!lyrics.text.is_empty());
    }
}

#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn lossless_resolves_a_stream() {
    let Some((client, account)) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let stream = client
        .stream_source(TRACK, StreamQuality::Lossless)
        .await
        .expect("a stream");
    println!(
        "plus={} codec={} bitrate={}",
        account.has_plus, stream.codec, stream.bitrate_kbps
    );
    assert!(stream.file_extension().is_some());
    if account.has_plus {
        assert!(stream.codec.starts_with("flac"), "got {}", stream.codec);
    }
}

/// Creates a playlist, edits it, and deletes it.
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN; writes to the account"]
async fn a_playlist_can_be_edited_and_deleted() {
    let Some((client, _)) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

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

#[tokio::test]
#[ignore = "needs the network"]
async fn stations_are_listed_without_a_token() {
    let client = Client::anonymous().expect("client");

    let stations = client.stations().await.expect("stations");
    println!("stations: {}", stations.len());
    assert!(stations.len() > 100);

    let rock = StationId::genre("rock");
    let station = client.station(&rock).await.expect("the station");
    println!("{station:?}");
    assert_eq!(station.id, rock);
}

/// Starts a session and reports the start, but plays nothing.
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn a_radio_session_continues_without_repeats() {
    let Some((client, _)) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let mut seeds = vec![StationId::genre("rock")];
    seeds.extend(
        StationSettings {
            diversity: StationDiversity::Discover,
            ..StationSettings::default()
        }
        .seeds(),
    );
    let session = client.start_radio(&seeds).await.expect("a session");
    assert!(!session.batch.tracks.is_empty());

    client
        .send_radio_feedback(&session.id, &WaveFeedback::WaveStarted)
        .await
        .expect("feedback");

    let played: Vec<String> = session.batch.tracks.into_iter().map(|t| t.id).collect();
    let next = client
        .radio_batch(&session.id, &played)
        .await
        .expect("a batch");
    println!("first {} next {}", played.len(), next.tracks.len());
    assert!(next.tracks.iter().all(|track| !played.contains(&track.id)));
}

#[tokio::test]
#[ignore = "needs the network"]
async fn an_artist_is_found_and_described() {
    let client = Client::anonymous().expect("client");

    let found = client
        .search("Каста", SearchScope::Artists, 0)
        .await
        .expect("search");
    let kasta = found.artists.first().expect("an artist");
    println!("{kasta:?}");
    assert_eq!(kasta.id, 41126);

    let overview = client.artist_overview(kasta.id).await.expect("overview");
    assert_eq!(overview.artist, *kasta);
    assert!(!overview.popular_tracks.is_empty());
    assert!(!overview.albums.is_empty());
    assert!(overview.monthly_listeners.is_some());

    let similar = client.similar_artists(kasta.id).await.expect("similar");
    println!("similar: {}", similar.len());
    assert!(similar.len() >= overview.similar_artists.len());

    let unknown = client.artist_overview(99_999_999).await;
    println!("unknown: {unknown:?}");
    assert!(unknown.is_err());
}

#[tokio::test]
#[ignore = "needs the network"]
async fn the_chart_is_in_order() {
    let client = Client::anonymous().expect("client");

    for region in [None, Some("world"), Some("russia")] {
        let chart = client.chart(region).await.expect("chart");
        println!("{region:?}: {} entries, {:?}", chart.len(), chart.first());
        assert!(chart.len() > 50);
        assert!(chart.is_sorted_by_key(|entry| entry.position));
        assert!(chart.iter().all(|entry| entry.track.album_title.is_some()));
        assert!(chart.iter().all(|entry| {
            let artists = &entry.track.artist_refs;
            !artists.is_empty() && artists.iter().all(|artist| artist.id.is_some())
        }));
    }
}

/// Picks nothing, so the account's recommendations stay as they are.
#[tokio::test]
#[ignore = "needs the network and a token in YM_TOKEN"]
async fn the_wizard_offers_artists() {
    let Some((client, _)) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let status = client.wizard_status(None).await.expect("the status");
    println!("wizard: {status:?}");

    let growth = WizardGrowth::Vertical;
    let first = client
        .wizard_initial_artists(None, 3, 3, growth)
        .await
        .expect("the first grid");
    println!(
        "first grid: {} artists, {} genres, progress {:?}",
        first.artists.len(),
        first.genres.len(),
        first.likes.progress
    );
    assert!(!first.artists.is_empty());

    let mut grid: Vec<WizardCell> = first
        .artists
        .iter()
        .filter_map(|offered| {
            Some(WizardCell {
                artist_id: Some(offered.artist.id),
                position: offered.position?,
            })
        })
        .collect();
    assert!(!grid.is_empty(), "no artist has a position");
    println!(
        "positions: {:?}",
        grid.iter().map(|cell| cell.position).collect::<Vec<_>>()
    );

    // The service only fills empty cells: a full grid gets no artists.
    let next_row = grid.iter().map(|cell| cell.position.y).max().unwrap_or(0) + 1;
    let mut columns: Vec<i32> = grid.iter().map(|cell| cell.position.x).collect();
    columns.sort_unstable();
    columns.dedup();
    grid.extend(columns.into_iter().map(|x| WizardCell {
        artist_id: None,
        position: WizardPosition { x, y: next_row },
    }));

    let similar = client
        .wizard_similar_artists(&grid, None, growth)
        .await
        .expect("similar artists");
    println!("wizard similar: {} artists", similar.artists.len());
    assert!(!similar.artists.is_empty(), "the empty row was not filled");
}
