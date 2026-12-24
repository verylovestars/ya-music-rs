# ya-music

Unofficial [Yandex Music](https://music.yandex.ru) client for Rust.

This project is not affiliated with Yandex. The API is undocumented and can
change without notice.

- Device sign-in (OAuth): the user confirms a code on the Yandex page. Tokens can be
  refreshed.
- Search by section and page, with correct escaping of the query.
- Track lookup, single or batched.
- Library: like and dislike tracks and artists, like albums and playlists, read
  artists, albums and playlists, create and edit playlists.
- Catalog: lyrics, similar tracks and artists, artist overview, track and album
  pages, the chart, search suggestions.
- Radio: My Wave, every other station, and radio sessions from any mix of seeds.
- Personal playlists, play history, genres.
- Artist wizard: pick favourite artists to tune the recommendations.
- Ynison: see what plays on the account's devices, and control it (optional).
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
| Likes | `likes_snapshot`, `liked_track_ids`, `disliked_track_ids`, `disliked_artists`, `like_track`, `unlike_track`, `dislike_track`, `undislike_track`, `like_artist`, `unlike_artist`, `dislike_artist`, `undislike_artist`, `like_album`, `unlike_album`, `like_playlist`, `unlike_playlist` |
| Catalog | `artists`, `artist_overview`, `similar_artists`, `artist_tracks`, `artist_albums`, `chart`, `albums`, `playlists`, `own_playlists` |
| Playlist editing | `create_playlist`, `rename_playlist`, `set_playlist_visibility`, `delete_playlist`, `add_playlist_tracks`, `insert_playlist_tracks`, `remove_playlist_tracks` |
| Discovery | `personal_playlists`, `recent_tracklists`, `tracklist`, `genres` |
| My Wave | `wave_batch`, `send_wave_feedback` |
| Stations | `stations`, `station`, `station_batch`, `send_station_feedback`, `set_station_settings` |
| Radio sessions | `start_radio`, `radio_batch`, `send_radio_feedback` |
| Artist wizard | `wizard_status`, `wizard_initial_artists`, `wizard_similar_artists`, `wizard_pick_artist`, `wizard_like`, `wizard_unlike`, `wizard_close`, `wizard_finish` |

Lossless files usually come encrypted. `StreamSource::key` then holds the key, and
its `decryptor` turns the download into audio, from any byte offset:

```rust,no_run
# fn example(stream: &ya_music::StreamSource, offset: u64, chunks: &mut [Vec<u8>]) {
if let Some(key) = &stream.key {
    let mut decryptor = key.decryptor(offset);
    for chunk in chunks {
        decryptor.decrypt(chunk);
    }
}
# }
```

`Client::builder()` sets a token and a `Proxy`. `DeviceFlow::refresh` renews an
expired token.

With the `ynison` feature, `ynison::Remote` has `state`, `changed`, `pause`,
`resume`, `next_track`, `previous_track`, `set_volume` and `set_device_volume`.

Free functions: `cover_url`, `fetch_cover`, `liked_tracks_url`. Full docs are
on [docs.rs](https://docs.rs/ya-music).

## Features

| Feature | Default | Effect |
| --- | --- | --- |
| `bundled-runtime` | yes | Runs requests on a small internal tokio runtime, so you can await from any executor. Without it, call from inside tokio. |
| `keyring` | no | `TokenStore`: keeps the tokens in the OS keychain. |
| `ynison` | no | `ynison::Remote`: a remote control for the account's devices. |
| `dotenv` | no | `Config::from_env` and `AccessToken::from_env` also load a `.env` file. |

## Tests

`cargo test` needs no network. It also compiles the usage example above.

`scripts/live-test.sh` asks for a token and runs the live tests in `tests/`. Name
test files to run only those: `scripts/live-test.sh live_catalog`.

The `#[ignore]`d tests need the network, and most of them a real account whose
token is read from `YM_TOKEN`. Run them with `cargo test -- --ignored --nocapture`,
or add `--features dotenv` before the first `--` to read `YM_TOKEN` from `.env`:

- `tests/live_stream.rs`: resolves stream URLs against the real service, and decrypts
  the start of a lossless file.
- `tests/live_likes.rs`: likes and unlikes a track, an album and an artist, then
  restores the library.
- `tests/live_catalog.rs`: similar tracks, suggestions, artists, stations and the
  chart (anonymous), lyrics, lossless, a radio session and the artist wizard's grid,
  and a playlist that it creates, edits and deletes.
- `tests/live_ynison.rs`: reads the Ynison session and controls nothing. Needs
  `--features ynison`.
- the probes in `src/client/probes.rs`: read-only, print the shape of live
  responses (not their content).

## License

MIT or Apache-2.0, at your option
