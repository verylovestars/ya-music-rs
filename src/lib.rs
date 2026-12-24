//! A Yandex Music client.
//!
//! The API is unofficial and undocumented, and can change without notice.
//!
//! [`Client`] is the entry point.
//!
//! ```no_run
//! # async fn example() -> Result<(), ya_music::Error> {
//! use ya_music::{Client, Config, DeviceFlow};
//!
//! // Anonymous: no token, no sign-in wall.
//! let client = Client::anonymous()?;
//! assert!(!client.is_authenticated());
//!
//! // Sign in without ever handling the account password.
//! let flow = DeviceFlow::new(Config::from_env()?)?;
//! let grant = flow.begin().await?;
//! println!("Open {} and enter {}", grant.verification_url, grant.user_code);
//! # Ok(())
//! # }
//! ```

mod account;
mod auth;
mod catalog;
mod cipher;
mod client;
mod config;
mod cover;
mod endpoints;
mod error;
mod genre;
mod library;
mod personal;
mod playback;
mod recent;
mod runtime;
mod search;
mod station;
mod stream;
mod token;
#[cfg(feature = "keyring")]
mod token_store;
mod track;
mod tracklist;
mod wave;
mod wire;
mod wizard;
#[cfg(feature = "ynison")]
pub mod ynison;

pub use account::Account;
pub use auth::{DeviceFlow, DeviceGrant, GrantStatus};
pub use catalog::{ArtistOverview, ChartEntry, ChartMovement, Lyrics, LyricsFormat, Page};
pub use cipher::{StreamDecryptor, StreamKey};
pub use client::{ARTIST_PAGE_SIZE, Client, ClientBuilder, PlaylistVisibility};
pub use config::{Config, DEFAULT_DEVICE_NAME};
pub use cover::{CoverSize, cover_url, fetch_cover};
pub use error::{Error, SignInFailure};
pub use genre::Genre;
pub use jiff::Timestamp;
pub use library::{Album, Artist, ArtistRef, LikesSnapshot, Playlist};
pub use personal::PersonalPlaylist;
pub use playback::{Playback, PlaybackAccess};
pub use recent::RecentTracklist;
pub use reqwest::Proxy;
pub use runtime::run_on_runtime;
pub use search::{LAST_SEARCH_PAGE, SearchPage, SearchScope};
pub use station::{
    RadioSession, Station, StationDiversity, StationId, StationLanguage, StationMood,
    StationSettings,
};
pub use stream::{StreamQuality, StreamSource};
pub use token::{AccessToken, RefreshToken, TokenGrant};
#[cfg(feature = "keyring")]
pub use token_store::{TokenStore, TokenStoreError};
pub use track::Track;
pub use tracklist::{PlaylistId, Tracklist, TracklistId, liked_tracks_url};
pub use wave::{WaveBatch, WaveFeedback};
pub use wizard::{
    WizardArtist, WizardArtists, WizardCell, WizardEntryPoint, WizardGrowth, WizardLikes,
    WizardPosition, WizardProgress, WizardStatus,
};

/// Compiles the README example.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
