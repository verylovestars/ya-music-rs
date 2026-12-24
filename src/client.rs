use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::sync::{Arc, OnceLock};

use reqwest::RequestBuilder;
use serde::de::{DeserializeOwned, IgnoredAny};
use tokio::task::JoinSet;

use crate::account::{Account, AccountStatus};
use crate::endpoints::{Endpoints, fetch};
use crate::error::Error;
use crate::genre::{Genre, WireGenre, flatten};
use crate::library::{
    Album, Artist, ArtistResult, CollectionResult, LikesSnapshot, Playlist, WireAlbum, WirePlaylist,
};
use crate::personal::{GeneratedPlaylist, PersonalPlaylist};
use crate::playback::{Playback, PlaybackAccess, resolve_access, resolve_playback};
use crate::recent::{PlayContext, RecentTracklist};
use crate::runtime::run_on_runtime;
use crate::search::{SearchPage, SearchResults, SearchScope};
use crate::stream::{StreamQuality, StreamSource, resolve_stream};
use crate::token::AccessToken;
use crate::track::{Track, WireTrack};
use crate::tracklist::{AlbumWithTracks, PlaylistId, PlaylistWithTracks, Tracklist, TracklistId};
use crate::wave::{StationTracks, WaveBatch, WaveFeedback};
use crate::wire::Landing;

/// How many artists are requested at the same time.
const MAX_CONCURRENT_REQUESTS: usize = 8;

/// Sort `found` into the requested order, dropping ids with no answer. The service
/// promises neither an order nor an answer for every id.
fn in_requested_order<Id: Eq + Hash, T>(
    requested: impl IntoIterator<Item = Id>,
    found: impl IntoIterator<Item = (Id, T)>,
) -> Vec<T> {
    let mut by_id: HashMap<Id, T> = found.into_iter().collect();

    requested
        .into_iter()
        .filter_map(|id| by_id.remove(&id))
        .collect()
}

#[derive(Clone)]
enum Auth {
    Anonymous,
    /// The id is empty until [`Client::account`] reads it. The library endpoints are
    /// addressed by it.
    Account {
        uid: Arc<OnceLock<u64>>,
    },
}

/// The entry point to Yandex Music.
///
/// Library calls need an account: use [`Client::authenticated`], then call
/// [`Client::account`] once to read the account id. Without a token they answer
/// [`Error::AccountRequired`], and without the id [`Error::AccountNotLoaded`]. Either
/// way they send nothing.
///
/// Clones are cheap, and share the connections and the account id.
#[derive(Clone)]
pub struct Client {
    endpoints: Endpoints,
    auth: Auth,
}

impl Client {
    /// A client with no token.
    pub fn anonymous() -> Result<Self, Error> {
        Self::builder().build()
    }

    /// A client carrying a token. The token is not validated here: call
    /// [`Client::account`] for that.
    pub fn authenticated(token: &AccessToken) -> Result<Self, Error> {
        Self::builder().token(token.clone()).build()
    }

    /// A builder, for a client with a proxy.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// Whether this client carries a token. Says nothing about its validity.
    #[must_use]
    pub const fn is_authenticated(&self) -> bool {
        matches!(self.auth, Auth::Account { .. })
    }

    /// Fail when this client carries no token.
    const fn require_token(&self) -> Result<(), Error> {
        if self.is_authenticated() {
            Ok(())
        } else {
            Err(Error::AccountRequired)
        }
    }

    /// The account id, which [`Client::account`] has to have read.
    fn account_uid(&self) -> Result<u64, Error> {
        match &self.auth {
            Auth::Anonymous => Err(Error::AccountRequired),
            Auth::Account { uid } => uid.get().copied().ok_or(Error::AccountNotLoaded),
        }
    }

    /// Send a request on this crate's runtime and take the result out of its
    /// envelope. `subject` names the request in error messages.
    async fn fetch<T>(&self, request: RequestBuilder, subject: &'static str) -> Result<T, Error>
    where
        T: DeserializeOwned + Send + 'static,
    {
        run_on_runtime(fetch(request, subject)).await?
    }

    /// Send a request whose result says nothing beyond success.
    async fn submit(&self, request: RequestBuilder, subject: &'static str) -> Result<(), Error> {
        self.fetch::<IgnoredAny>(request, subject).await?;

        Ok(())
    }

    /// Fetch the account, and remember its id for library calls.
    ///
    /// Also validates the token: a rejected one fails here. So does one the service
    /// accepts but ties to no account, with [`Error::InvalidCredentials`]. An
    /// anonymous client succeeds.
    pub async fn account(&self) -> Result<Account, Error> {
        let status: AccountStatus = self
            .fetch(self.endpoints.account_status(), "the account status")
            .await?;

        self.remember_account_uid(status.account.uid)?;

        Ok(Account::from_wire(status))
    }

    /// Keep the id the service answered with. The service can answer a token it does
    /// not recognise as if there were none, with success and no id.
    fn remember_account_uid(&self, answered: Option<u64>) -> Result<(), Error> {
        if let Auth::Account { uid } = &self.auth {
            // Already set after the first call. A token's account does not change.
            let _ = uid.set(answered.ok_or(Error::InvalidCredentials)?);
        }

        Ok(())
    }

    /// How much of a track this session may play.
    pub async fn playback_access(&self, track_id: &str) -> Result<PlaybackAccess, Error> {
        let endpoints = self.endpoints.clone();
        let track_id = track_id.to_owned();

        run_on_runtime(async move { Ok(resolve_access(&endpoints, &track_id).await?.access) })
            .await?
    }

    /// A track's metadata, how much of it may be played, and a playable stream, with
    /// no request repeated.
    ///
    /// No stream is requested for an unavailable track.
    pub async fn playback(
        &self,
        track_id: &str,
        quality: StreamQuality,
    ) -> Result<Playback, Error> {
        let endpoints = self.endpoints.clone();
        let track_id = track_id.to_owned();

        run_on_runtime(async move { resolve_playback(&endpoints, &track_id, quality).await })
            .await?
    }

    /// A playable stream for a track, without checking the playback access.
    ///
    /// Use [`Client::playback`] to get the access as well.
    pub async fn stream_source(
        &self,
        track_id: &str,
        quality: StreamQuality,
    ) -> Result<StreamSource, Error> {
        let endpoints = self.endpoints.clone();
        let track_id = track_id.to_owned();

        run_on_runtime(async move { resolve_stream(&endpoints, &track_id, quality, None).await })
            .await?
    }

    /// Fetch one track's metadata by id.
    pub async fn track(&self, track_id: &str) -> Result<Track, Error> {
        self.fetch::<Vec<WireTrack>>(self.endpoints.track(track_id), "the track")
            .await?
            .first()
            .and_then(WireTrack::to_track)
            .ok_or_else(|| Error::NotFound(format!("track {track_id}")))
    }

    /// Metadata for a batch of tracks, in the requested order.
    ///
    /// Ids the service does not answer for are left out, so do not match the
    /// result to `track_ids` by position.
    pub async fn tracks(&self, track_ids: &[String]) -> Result<Vec<Track>, Error> {
        if track_ids.is_empty() {
            return Ok(Vec::new());
        }

        let answered: Vec<WireTrack> = self
            .fetch(self.endpoints.tracks(track_ids), "the tracks")
            .await?;
        let found = answered
            .iter()
            .filter_map(WireTrack::to_track)
            .map(|track| (track.id.clone(), track));

        Ok(in_requested_order(track_ids.iter().cloned(), found))
    }

    /// Fetch one page of search results. Works without a token.
    ///
    /// Pages start at 0 and end at [`crate::LAST_SEARCH_PAGE`]. `text` is escaped
    /// here, so pass it as typed.
    pub async fn search(
        &self,
        text: &str,
        scope: SearchScope,
        page: u32,
    ) -> Result<SearchPage, Error> {
        let request = self.endpoints.search(text, scope.type_param(), page);
        let results: SearchResults = self.fetch(request, "the search").await?;

        Ok(results.into_page(scope, page))
    }

    /// The ids of the account's liked artists, albums and playlists, and the time of
    /// its newest track like, in one request.
    ///
    /// Needs a token, but not a prior [`Client::account`] call.
    pub async fn likes_snapshot(&self) -> Result<LikesSnapshot, Error> {
        self.require_token()?;

        let answer: CollectionResult = self
            .fetch(self.endpoints.collection_sync(), "the collection")
            .await?;

        Ok(LikesSnapshot::from_wire(answer.values))
    }

    /// Metadata for a set of artists, in the requested order.
    ///
    /// Sends one request per id, a few at a time, because the service has no batch
    /// form. Artists that fail to load are left out. When none loads, this fails with
    /// the first error.
    pub async fn artists(&self, ids: &[u64]) -> Result<Vec<Artist>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let requested = ids.to_vec();
        let endpoints = self.endpoints.clone();

        run_on_runtime(async move {
            let mut waiting = requested
                .iter()
                .map(|id| fetch::<ArtistResult>(endpoints.artist(*id), "the artist"));
            let mut running = JoinSet::new();
            for request in waiting.by_ref().take(MAX_CONCURRENT_REQUESTS) {
                running.spawn(request);
            }

            let mut found = PartialResults::default();
            while let Some(finished) = running.join_next().await {
                if let Some(request) = waiting.next() {
                    running.spawn(request);
                }

                found.add(
                    finished
                        .unwrap_or_else(|error| Err(Error::Runtime(error.into())))
                        .map(|answer| Artist::from_wire(&answer.artist)),
                );
            }

            let found = found.into_result()?;
            Ok(in_requested_order(
                requested.iter().copied(),
                found.into_iter().map(|artist| (artist.id, artist)),
            ))
        })
        .await?
    }

    /// Metadata for a batch of albums, in the requested order.
    ///
    /// Albums the service does not answer for are left out.
    pub async fn albums(&self, ids: &[u64]) -> Result<Vec<Album>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let answered: Vec<WireAlbum> = self.fetch(self.endpoints.albums(ids), "the albums").await?;
        let found = answered
            .iter()
            .filter_map(Album::from_wire)
            .map(|album| (album.id, album));

        Ok(in_requested_order(ids.iter().copied(), found))
    }

    /// The playlists this account owns, in the service's order.
    ///
    /// The liked-tracks playlist is not among them.
    pub async fn own_playlists(&self) -> Result<Vec<Playlist>, Error> {
        let request = self.endpoints.own_playlists(self.account_uid()?);
        let answered: Vec<WirePlaylist> = self.fetch(request, "the playlists").await?;

        Ok(answered.iter().filter_map(Playlist::from_wire).collect())
    }

    /// Metadata for a set of playlists, in the requested order. Needs a token.
    ///
    /// Sends one request per distinct owner. Playlists that fail to load are left
    /// out. When none loads, this fails with the first error.
    pub async fn playlists(&self, ids: &[PlaylistId]) -> Result<Vec<Playlist>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        self.require_token()?;

        let mut kinds_by_owner: HashMap<u64, Vec<u64>> = HashMap::new();
        for id in ids {
            kinds_by_owner
                .entry(id.owner_uid)
                .or_default()
                .push(id.kind);
        }

        let mut found = PartialResults::default();
        for (owner_uid, kinds) in kinds_by_owner {
            let request = self.endpoints.playlists(owner_uid, &kinds);
            let answered = self
                .fetch::<Vec<WirePlaylist>>(request, "the playlists")
                .await;

            found.add(answered.map(|playlists| {
                playlists
                    .iter()
                    .filter_map(Playlist::from_wire)
                    .collect::<Vec<_>>()
            }));
        }

        let found = found.into_result()?;
        Ok(in_requested_order(
            ids.iter().copied(),
            found.into_iter().map(|playlist| (playlist.id, playlist)),
        ))
    }

    /// Create a public playlist and return it.
    pub async fn create_playlist(&self, title: &str) -> Result<Playlist, Error> {
        let account_uid = self.account_uid()?;

        let title = title.trim();
        if title.is_empty() {
            return Err(Error::InvalidArgument("a playlist needs a title"));
        }

        let request = self.endpoints.create_playlist(account_uid, title);
        let created: WirePlaylist = self.fetch(request, "creating a playlist").await?;

        Playlist::from_wire(&created).ok_or_else(|| {
            Error::MalformedResponse("the new playlist has no owner, kind or title".to_owned())
        })
    }

    /// The playlists the service generates for this account, such as the playlist of
    /// the day.
    pub async fn personal_playlists(&self) -> Result<Vec<PersonalPlaylist>, Error> {
        self.require_token()?;

        let request = self.endpoints.landing("personalplaylists");
        let landing: Landing<GeneratedPlaylist> = self.fetch(request, "the landing feed").await?;

        Ok(landing.into_personal_playlists())
    }

    /// The albums and playlists the account played recently, newest first.
    pub async fn recent_tracklists(&self) -> Result<Vec<RecentTracklist>, Error> {
        self.require_token()?;

        let request = self.endpoints.landing("play_contexts");
        let landing: Landing<PlayContext> = self.fetch(request, "the play history").await?;

        Ok(landing.into_recent_tracklists())
    }

    /// Fetch one album or playlist with its tracks. Works without a token.
    pub async fn tracklist(&self, id: TracklistId) -> Result<Tracklist, Error> {
        match id {
            TracklistId::Album(id) => {
                let request = self.endpoints.album_with_tracks(id);
                let album: AlbumWithTracks = self.fetch(request, "the album").await?;

                Ok(album.into_tracklist(id))
            }
            TracklistId::Playlist(id) => {
                let request = self.endpoints.playlist_with_tracks(id);
                let playlist: PlaylistWithTracks = self.fetch(request, "the playlist").await?;

                Ok(playlist.into_tracklist(id))
            }
        }
    }

    /// Every genre the service names, flattened. Works without a token.
    pub async fn genres(&self) -> Result<Vec<Genre>, Error> {
        let genres: Vec<WireGenre> = self.fetch(self.endpoints.genres(), "the genres").await?;

        Ok(flatten(&genres))
    }

    /// One batch of "Моя волна", continuing after `last_track_id` when given.
    ///
    /// `last_track_id` is the last track the listener already has.
    pub async fn wave_batch(&self, last_track_id: Option<&str>) -> Result<WaveBatch, Error> {
        self.require_token()?;

        let request = self.endpoints.wave_tracks(last_track_id);
        let station: StationTracks = self.fetch(request, "the wave").await?;

        Ok(station.into_batch())
    }

    /// Tell the service what the listener did in "Моя волна".
    pub async fn send_wave_feedback(&self, feedback: &WaveFeedback) -> Result<(), Error> {
        self.require_token()?;

        let request = self
            .endpoints
            .wave_feedback(feedback.batch_id())
            .json(&feedback.to_body(chrono::Utc::now()));

        run_on_runtime(async move {
            request.send().await?.error_for_status()?;

            Ok(())
        })
        .await?
    }
}

/// Builds a [`Client`] with settings beyond a token.
///
/// ```no_run
/// # fn example() -> Result<(), ya_music::Error> {
/// let client = ya_music::Client::builder()
///     .proxy(ya_music::Proxy::all("socks5h://127.0.0.1:1080")?)
///     .build()?;
/// # Ok(())
/// # }
/// ```
#[derive(Default)]
#[must_use]
pub struct ClientBuilder {
    token: Option<AccessToken>,
    proxy: Option<reqwest::Proxy>,
}

impl ClientBuilder {
    /// Carry this token. Without one the client is anonymous.
    pub fn token(mut self, token: AccessToken) -> Self {
        self.token = Some(token);
        self
    }

    /// Send every request through this proxy.
    pub fn proxy(mut self, proxy: reqwest::Proxy) -> Self {
        self.proxy = Some(proxy);
        self
    }

    /// Build the client.
    pub fn build(self) -> Result<Client, Error> {
        let auth = if self.token.is_some() {
            Auth::Account {
                uid: Arc::default(),
            }
        } else {
            Auth::Anonymous
        };

        Ok(Client {
            endpoints: Endpoints::new(self.token.as_ref(), self.proxy)?,
            auth,
        })
    }
}

impl fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("proxy", &self.proxy.is_some())
            .finish()
    }
}

/// What several requests found, and the first error among them.
struct PartialResults<T> {
    found: Vec<T>,
    first_error: Option<Error>,
}

impl<T> Default for PartialResults<T> {
    fn default() -> Self {
        Self {
            found: Vec::new(),
            first_error: None,
        }
    }
}

impl<T> PartialResults<T> {
    fn add(&mut self, answer: Result<impl IntoIterator<Item = T>, Error>) {
        match answer {
            Ok(items) => self.found.extend(items),
            Err(error) => {
                self.first_error.get_or_insert(error);
            }
        }
    }

    /// One failure must not lose the other results, but nothing except failures is a
    /// failure, such as an expired session.
    fn into_result(self) -> Result<Vec<T>, Error> {
        match self.first_error {
            Some(error) if self.found.is_empty() => Err(error),
            _ => Ok(self.found),
        }
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The HTTP client holds the `Authorization` header, so it is not printed.
        f.debug_struct("Client")
            .field("authenticated", &self.is_authenticated())
            .finish_non_exhaustive()
    }
}

mod catalog;
mod library;
mod playlists;

pub use catalog::ARTIST_PAGE_SIZE;
pub use playlists::PlaylistVisibility;

#[cfg(test)]
mod probes;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anonymous_client_refuses_account_bound_requests() {
        let client = Client::anonymous().expect("a client with no token is always constructible");

        assert!(!client.is_authenticated());
        assert!(matches!(
            client.require_token(),
            Err(Error::AccountRequired)
        ));
    }

    #[test]
    fn an_authenticated_client_permits_account_bound_requests() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("token accepted");

        assert!(client.is_authenticated());
        assert!(client.require_token().is_ok());
    }

    #[test]
    fn a_token_with_no_account_is_rejected() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("built");

        assert!(matches!(
            client.remember_account_uid(None),
            Err(Error::InvalidCredentials)
        ));
        assert!(client.remember_account_uid(Some(7)).is_ok());
        assert!(matches!(client.account_uid(), Ok(7)));

        let anonymous = Client::anonymous().expect("built");
        assert!(anonymous.remember_account_uid(None).is_ok());
    }

    #[test]
    fn the_client_debug_does_not_leak_the_token() {
        let client = Client::authenticated(&AccessToken::new("y0_AgAAAABsecret")).expect("built");

        let rendered = format!("{client:?}");

        assert!(!rendered.contains("y0_AgAAAABsecret"));
        assert!(rendered.contains("authenticated: true"));
    }

    #[tokio::test]
    async fn account_bound_requests_are_refused_without_reaching_the_network() {
        let client = Client::anonymous().expect("built");

        assert!(matches!(
            client.liked_track_ids().await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.personal_playlists().await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.wave_batch(None).await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.unlike_track("42").await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.like_track("42").await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.recent_tracklists().await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.likes_snapshot().await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.own_playlists().await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            client.create_playlist("Вечер").await,
            Err(Error::AccountRequired)
        ));
    }

    #[tokio::test]
    async fn creating_a_playlist_needs_read_account_status() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("token accepted");

        assert!(matches!(
            client.create_playlist("Вечер").await,
            Err(Error::AccountNotLoaded)
        ));
    }

    /// `collection/sync` is not addressed by the account id, so it needs only a token.
    #[tokio::test]
    async fn a_uid_addressed_request_needs_read_account_status() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("token accepted");

        assert!(matches!(
            client.own_playlists().await,
            Err(Error::AccountNotLoaded)
        ));
        assert!(
            client.require_token().is_ok(),
            "collection/sync is account-bound but not uid-addressed"
        );
    }

    #[tokio::test]
    async fn an_entity_like_is_refused_until_the_account_uid_is_known() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("token accepted");

        assert!(client.require_token().is_ok(), "the token is accepted");
        assert!(matches!(
            client.like_album(9_018_708).await,
            Err(Error::AccountNotLoaded)
        ));
        assert!(matches!(
            client
                .unlike_playlist(PlaylistId {
                    owner_uid: 692_529_388,
                    kind: 1_042
                })
                .await,
            Err(Error::AccountNotLoaded)
        ));
    }

    #[tokio::test]
    async fn a_dislike_is_refused_until_the_account_uid_is_known() {
        let anonymous = Client::anonymous().expect("built");

        assert!(matches!(
            anonymous.disliked_track_ids().await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            anonymous.dislike_track("2").await,
            Err(Error::AccountRequired)
        ));
        assert!(matches!(
            anonymous.undislike_track("2").await,
            Err(Error::AccountRequired)
        ));

        let unread = Client::authenticated(&AccessToken::new("a-token")).expect("token accepted");

        assert!(unread.require_token().is_ok(), "the token is accepted");
        assert!(matches!(
            unread.disliked_track_ids().await,
            Err(Error::AccountNotLoaded)
        ));
        assert!(matches!(
            unread.dislike_track("2").await,
            Err(Error::AccountNotLoaded)
        ));
        assert!(matches!(
            unread.undislike_track("2").await,
            Err(Error::AccountNotLoaded)
        ));
    }

    #[tokio::test]
    async fn an_empty_batch_asks_nothing() {
        let client = Client::anonymous().expect("built");

        assert_eq!(client.tracks(&[]).await.expect("no request"), Vec::new());
        assert_eq!(client.artists(&[]).await.expect("no request"), Vec::new());
        assert_eq!(client.albums(&[]).await.expect("no request"), Vec::new());
    }

    fn track(id: &str) -> (String, Track) {
        let track = Track {
            id: id.to_string(),
            title: format!("track {id}"),
            artists: String::new(),
            cover_uri: None,
            duration: None,
            album_id: None,
            genre_id: None,
        };

        (id.to_string(), track)
    }

    #[test]
    fn tracks_are_returned_in_the_requested_order() {
        let requested: Vec<String> = ["10", "20", "30", "40"]
            .iter()
            .map(ToString::to_string)
            .collect();

        let answered = vec![track("40"), track("10"), track("20")];

        let ordered = in_requested_order(requested, answered);

        assert_eq!(
            ordered.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["10", "20", "40"],
            "the batch was not re-sorted into the requested order"
        );
    }

    #[test]
    fn a_repeated_id_is_not_duplicated() {
        let requested: Vec<String> = ["10", "10"].iter().map(ToString::to_string).collect();

        let ordered = in_requested_order(requested, vec![track("10")]);

        assert_eq!(ordered.len(), 1);
    }

    #[test]
    fn a_failure_is_reported_only_when_nothing_was_found() {
        let mut nothing = PartialResults::<u64>::default();
        nothing.add(Err::<Vec<_>, _>(Error::SessionExpired));
        nothing.add(Err::<Vec<_>, _>(Error::AccountRequired));
        assert!(matches!(nothing.into_result(), Err(Error::SessionExpired)));

        let mut something = PartialResults::default();
        something.add(Err::<Vec<_>, _>(Error::SessionExpired));
        something.add(Ok(vec![1]));
        assert_eq!(something.into_result().expect("one was found"), [1]);
    }

    /// Callers spawn these on multi-threaded executors.
    #[test]
    fn futures_are_send() {
        fn assert_send(_: impl Send) {}

        let client = Client::anonymous().expect("built");
        assert_send(client.account());
        assert_send(client.artists(&[1]));
        assert_send(client.playlists(&[]));
        assert_send(client.playback("1", StreamQuality::High));
    }

    #[test]
    fn clones_share_the_account_id() {
        let client = Client::authenticated(&AccessToken::new("a-token")).expect("token accepted");
        let clone = client.clone();

        let Auth::Account { uid } = &client.auth else {
            panic!("the client carries a token");
        };
        uid.set(7).expect("not set before");

        assert_eq!(clone.account_uid().expect("the id is known"), 7);
    }
}
