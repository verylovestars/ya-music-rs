# ya-music

Unofficial [Yandex Music](https://music.yandex.ru) client for Rust.

This project is not affiliated with Yandex. The API is undocumented and can
change without notice.

- Device sign-in (OAuth): the user confirms a code on the Yandex page.
- Search by section and page, with correct escaping of the query.
- Track lookup, single or batched.
- Library: like and dislike tracks, like albums and playlists, read artists,
  albums and playlists, create and edit playlists.
- Catalog: lyrics, similar tracks, artist track and album pages, search
  suggestions.
- My Wave batches and feedback, personal playlists, play history, genres.
- Playback: access level, signed stream URLs with quality selection, and
  cover URLs and images.
- Tolerant response models: one odd entry does not fail the whole answer.

## Install

```sh
cargo add ya-music
```

Requires Rust 1.96 or later. The example below also uses `tokio` with its `time`
feature.

## Usage

```rust,no_run
use ya_music::{Client, Config, DeviceFlow, SearchScope};

# async fn example() -> Result<(), ya_music::Error> {
// Anonymous client.
let client = Client::anonymous()?;
let page = client.search("Daft Punk", SearchScope::Tracks, 0).await?;

// Sign in. Reads YM_CLIENT_ID and YM_CLIENT_SECRET.
let flow = DeviceFlow::new(Config::from_env()?)?;
let grant = flow.begin().await?;
println!("Open {} and enter {}", grant.verification_url, grant.user_code);
let tokens = flow.poll_until_granted(&grant, tokio::time::sleep).await?;
// Keep `tokens.refresh`: `flow.refresh` turns it into a new access token.

let client = Client::authenticated(&tokens.access)?;
client.account().await?; // library calls need the account id this reads
let liked = client.liked_track_ids().await?;
# Ok(())
# }
```

This crate does not include an OAuth client pair. See `.env.example`:
`YM_CLIENT_ID` and `YM_CLIENT_SECRET` are required, and `YM_DEVICE_NAME`
(the name shown on the confirmation page) is optional.

## API overview

| Area | `Client` methods |
| --- | --- |
| Account | `account` |
| Tracks | `track`, `tracks`, `similar_tracks`, `lyrics` (plain or LRC) |
| Search | `search` (pages `0..=LAST_SEARCH_PAGE`), `search_suggestions` |
| Playback | `playback`, `playback_access`, `stream_source` (`StreamQuality::Lossless` for FLAC) |
| Likes | `likes_snapshot`, `liked_track_ids`, `disliked_track_ids`, `like_track`, `unlike_track`, `dislike_track`, `undislike_track`, `like_album`, `unlike_album`, `like_playlist`, `unlike_playlist` |
| Catalog | `artists`, `artist_tracks`, `artist_albums`, `albums`, `playlists`, `own_playlists` |
| Playlist editing | `create_playlist`, `rename_playlist`, `set_playlist_visibility`, `delete_playlist`, `add_playlist_tracks`, `insert_playlist_tracks`, `remove_playlist_tracks` |
| Discovery | `personal_playlists`, `recent_tracklists`, `tracklist`, `genres` |
| My Wave | `wave_batch`, `send_wave_feedback` |

`Client::builder()` sets a token and a `Proxy`.

Free functions: `cover_url`, `fetch_cover`, `liked_tracks_url`. Full docs are
on [docs.rs](https://docs.rs/ya-music).

## Features

| Feature | Default | Effect |
| --- | --- | --- |
| `bundled-runtime` | yes | Runs requests on a small internal tokio runtime, so you can await from any executor. Without it, call from inside tokio. |
| `keyring` | no | `TokenStore`: keeps the token in the OS keychain. |
| `dotenv` | no | `Config::from_env` and `AccessToken::from_env` also load a `.env` file. |

## Tests

`cargo test` needs no network. It also compiles the usage example above.

`scripts/live-test.sh` asks for a token and runs the live tests in `tests/`. Name
test files to run only those: `scripts/live-test.sh live_catalog`.

The `#[ignore]`d tests need the network, and most of them a real account whose
token is read from `YM_TOKEN`. Run them with `cargo test -- --ignored --nocapture`,
or add `--features dotenv` before the first `--` to read `YM_TOKEN` from `.env`:

- `tests/live_stream.rs`: resolves stream URLs against the real service.
- `tests/live_likes.rs`: likes and unlikes a track, then restores the library.
- `tests/live_catalog.rs`: similar tracks, suggestions and artist pages
  (anonymous), lyrics and lossless, and a playlist that it creates, edits and
  deletes.
- the probes in `src/client/probes.rs`: read-only, print the shape of live
  responses (not their content).

## License

MIT or Apache-2.0, at your option
