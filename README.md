# ya-music

Unofficial [Yandex Music](https://music.yandex.ru) client for Rust.

This project is not affiliated with Yandex. The API is undocumented and can
change without notice.

- Device sign-in (OAuth): the user confirms a code on the Yandex page.
- Search by section and page, with correct escaping of the query.
- Track lookup, single or batched.
- Library: like and dislike tracks, like albums and playlists, read artists,
  albums and playlists, create playlists.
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
let token = flow.poll_until_granted(&grant, tokio::time::sleep).await?;

let client = Client::authenticated(&token)?;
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
| Tracks | `track`, `tracks` |
| Search | `search` (pages `0..=LAST_SEARCH_PAGE`) |
| Playback | `playback`, `playback_access`, `stream_source` |
| Likes | `likes_snapshot`, `liked_track_ids`, `disliked_track_ids`, `like_track`, `unlike_track`, `dislike_track`, `undislike_track`, `like_album`, `unlike_album`, `like_playlist`, `unlike_playlist` |
| Catalog | `artists`, `albums`, `playlists`, `own_playlists`, `create_playlist` |
| Discovery | `personal_playlists`, `recent_tracklists`, `tracklist`, `genres` |
| My Wave | `wave_batch`, `send_wave_feedback` |

Free functions: `cover_url`, `fetch_cover`, `liked_tracks_url`. Full docs are
on [docs.rs](https://docs.rs/ya-music).

## Features

| Feature | Default | Effect |
| --- | --- | --- |
| `bundled-runtime` | yes | Runs requests on a small internal tokio runtime, so you can await from any executor. Without it, call from inside tokio. |
| `keyring` | no | `TokenStore`: keeps the token in the OS keychain. |
| `dotenv` | no | `Config::from_env` also loads a `.env` file. |

## Tests

`cargo test` needs no network. It also compiles the usage example above.

The `#[ignore]`d tests need the network, and most of them a real account whose
token is read from `YM_TOKEN`. Run them with `cargo test -- --ignored --nocapture`:

- `tests/live_stream.rs`: resolves stream URLs against the real service.
- `tests/live_likes.rs`: likes and unlikes a track, then restores the library.
- the probes in `src/client/probes.rs`: read-only, print the shape of live
  responses (not their content).

## License

MIT or Apache-2.0, at your option
