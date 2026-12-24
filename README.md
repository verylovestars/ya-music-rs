# ya-music

Unofficial [Yandex Music](https://music.yandex.ru) client for Rust.

This project is not affiliated with Yandex. The API is undocumented and can
change without notice.

- Device sign-in (OAuth): the user confirms a code on the Yandex page.
- Search by section and page, with correct escaping of the query.
- Library: likes, dislikes, albums, artists, playlists.
- My Wave batches and feedback, personal playlists, play history, genres.
- Stream URLs with quality selection, and cover images.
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

This crate does not include an OAuth client pair. See `.env.example`.

## Features

| Feature | Default | Effect |
| --- | --- | --- |
| `bundled-runtime` | yes | Runs requests on a small internal tokio runtime, so you can await from any executor. Without it, call from inside tokio. |
| `keyring` | no | `TokenStore`: keeps the token in the OS keychain. |
| `dotenv` | no | `Config::from_env` also loads a `.env` file. |

## Tests

`cargo test` needs no network. The `#[ignore]`d tests use a real account and
read its token from `YM_TOKEN`. `live_likes` changes the account's library and
then restores it.

## License

MIT or Apache-2.0, at your option
