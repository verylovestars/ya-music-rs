//! Like and unlike against a real account.
//!
//! Ignored by default: needs the network and a token in `YM_TOKEN`. Run with
//! `cargo test --test live_likes -- --ignored --nocapture`.
//!
//! The tests skip anything the account already likes, and unlike on every exit path,
//! so the library is left as it was.

use ya_music::{AccessToken, Client};

/// "Clint Eastwood" by Gorillaz.
const TRACK: &str = "20599729";

/// "Moon Trip Radio" by Clams Casino.
const ALBUM: u64 = 9_018_708;

/// Kasta.
const ARTIST: u64 = 41126;

async fn authenticated() -> Option<Client> {
    let token = AccessToken::from_env().expect("the environment is readable")?;
    let client = Client::authenticated(&token).expect("a token builds a client");
    client.account().await.expect("YM_TOKEN is accepted");
    Some(client)
}

#[tokio::test]
#[ignore = "mutates the real account's library, so run deliberately"]
async fn liking_then_unliking_a_track_restores_the_library() {
    let Some(client) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let before = match client.liked_track_ids().await {
        Ok(ids) => ids,
        Err(error) => {
            println!("skipped: could not read liked ids: {error}");
            return;
        }
    };

    if before.iter().any(|id| id == TRACK) {
        println!(
            "skipped: {TRACK} is already liked on this account, and picking a track \
             the user actually likes to unlike would corrupt their library"
        );
        return;
    }

    client.like_track(TRACK).await.expect("like_track succeeds");

    // Nothing may return early from here until the like is undone.
    let result: Result<(), String> = async {
        let after_like = client
            .liked_track_ids()
            .await
            .map_err(|error| format!("liked_track_ids after like failed: {error}"))?;

        if !after_like.iter().any(|id| id == TRACK) {
            return Err(format!(
                "{TRACK} was liked but does not appear in liked_track_ids"
            ));
        }

        Ok(())
    }
    .await;

    let unlike_result = client.unlike_track(TRACK).await;

    let after_unlike = client.liked_track_ids().await;

    println!("liked before: {} track(s)", before.len());
    println!("like result checked: {result:?}");
    println!("unlike_track result: {unlike_result:?}");

    unlike_result.expect("unlike_track succeeds");
    let after_unlike = after_unlike.expect("liked_track_ids after unlike succeeds");

    assert!(
        !after_unlike.iter().any(|id| id == TRACK),
        "{TRACK} is still present in liked_track_ids after unlike_track"
    );

    result.expect("the track appeared in liked_track_ids while liked");

    println!("round trip confirmed: {TRACK} liked, seen, unliked, and gone");
}

#[tokio::test]
#[ignore = "mutates the real account's library, so run deliberately"]
async fn liking_then_unliking_an_album_restores_the_library() {
    let Some(client) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let before = match client.likes_snapshot().await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            println!("skipped: could not read the collection: {error}");
            return;
        }
    };

    let is_present = |snapshot: &ya_music::LikesSnapshot| snapshot.album_ids.contains(&ALBUM);

    if is_present(&before) {
        println!(
            "skipped: album {ALBUM} is already liked on this account, and unliking one \
             the user actually likes would corrupt their library"
        );
        return;
    }

    client.like_album(ALBUM).await.expect("like_album succeeds");

    let seen = client.likes_snapshot().await;

    let unlike = client.unlike_album(ALBUM).await;
    let after = client.likes_snapshot().await;

    println!("liked albums before: {}", before.album_ids.len());
    println!("unlike result: {unlike:?}");

    unlike.expect("unlike_album succeeds");
    let after = after.expect("the collection after unlike succeeds");
    assert!(!is_present(&after), "album {ALBUM} survived the unlike");

    let seen = seen.expect("the collection while liked succeeds");
    assert!(
        is_present(&seen),
        "album {ALBUM} did not appear while liked"
    );

    println!("round trip confirmed: album {ALBUM} liked, seen, unliked, and gone");
}

#[tokio::test]
#[ignore = "mutates the real account's library, so run deliberately"]
async fn artist_reactions_can_be_set_and_taken_back() {
    let Some(client) = authenticated().await else {
        println!("skipped: YM_TOKEN is not set");
        return;
    };

    let liked = client.likes_snapshot().await.expect("the collection");
    let disliked = client.disliked_artists().await.expect("the dislikes");
    if liked.artist_ids.contains(&ARTIST) || disliked.iter().any(|artist| artist.id == ARTIST) {
        println!("skipped: the account already has an opinion on artist {ARTIST}");
        return;
    }

    let like = client.like_artist(ARTIST).await;
    let while_liked = client.likes_snapshot().await;
    let unlike = client.unlike_artist(ARTIST).await;

    let dislike = client.dislike_artist(ARTIST).await;
    let while_disliked = client.disliked_artists().await;
    let undislike = client.undislike_artist(ARTIST).await;

    let liked_after = client.likes_snapshot().await.expect("the collection");
    let disliked_after = client.disliked_artists().await.expect("the dislikes");

    like.expect("like_artist succeeds");
    unlike.expect("unlike_artist succeeds");
    dislike.expect("dislike_artist succeeds");
    undislike.expect("undislike_artist succeeds");

    let while_liked = while_liked.expect("the collection while liked");
    assert!(while_liked.artist_ids.contains(&ARTIST));
    let while_disliked = while_disliked.expect("the dislikes while disliked");
    assert!(while_disliked.iter().any(|artist| artist.id == ARTIST));

    assert!(!liked_after.artist_ids.contains(&ARTIST));
    assert!(disliked_after.iter().all(|artist| artist.id != ARTIST));
}
