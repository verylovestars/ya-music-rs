//! The requests this crate sends, and how their answers are read.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::{RequestBuilder, Url};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::error::Error;
use crate::station::StationId;
use crate::stream::Transport;
use crate::token::AccessToken;
use crate::tracklist::PlaylistId;
use crate::wire::Envelope;

const API_URL: &str = "https://api.music.yandex.net/";

/// The client the service is told it is talking to.
const CLIENT_ID: &str = "YandexMusicAndroid/24023621";

/// The codecs to ask for: MP3 and AAC in MP4, which common decoders can read. FLAC
/// and HE-AAC are left out, unless lossless is asked for.
pub(crate) const CODECS: &[&str] = &["mp3", "aac-mp4"];

/// The codecs to ask for when lossless is wanted. FLAC comes first, so the service
/// prefers it.
pub(crate) const LOSSLESS_CODECS: &[&str] = &["flac", "flac-mp4", "mp3", "aac-mp4"];

// The two keys are the same in every Yandex Music client. They sign requests and do
// not identify a user.
const FILE_INFO_KEY: &str = "p93jhgh689SBReK6ghtw62";
const DIRECT_LINK_SALT: &str = "XGRlBW9FXlekgbPrRHuSiA";

/// How long to wait for a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a response may stall. There is no limit on the whole request, because a
/// slow but moving download is fine.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Escapes everything outside the URL unreserved set, except the colon that joins the
/// parts of an id.
const ESCAPED: AsciiSet = NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b':');

/// What an account can think of a track or an artist.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Reaction {
    Like,
    Dislike,
}

impl Reaction {
    /// The path segment of the lists that hold the items.
    const fn path_segment(self) -> &'static str {
        match self {
            Self::Like => "likes",
            Self::Dislike => "dislikes",
        }
    }
}

/// Whether a request adds an item to a collection or removes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toggle {
    Add,
    Remove,
}

/// What can be liked besides a track.
#[derive(Debug, Clone, Copy)]
pub(crate) enum LikeTarget {
    Album(u64),
    Playlist(PlaylistId),
}

/// Builds requests. Clones share one connection pool.
#[derive(Clone)]
pub(crate) struct Endpoints {
    http: reqwest::Client,
}

impl Endpoints {
    pub(crate) fn new(
        token: Option<&AccessToken>,
        proxy: Option<reqwest::Proxy>,
    ) -> Result<Self, Error> {
        let mut headers = client_headers();

        if let Some(token) = token {
            let mut value = HeaderValue::from_str(&format!("OAuth {}", token.expose()))
                .map_err(|_| Error::InvalidCredentials)?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }

        Ok(Self {
            http: build_http_client_with(headers, proxy)?,
        })
    }

    pub(crate) fn get(&self, path: &str) -> RequestBuilder {
        self.http.get(format!("{API_URL}{path}"))
    }

    pub(crate) fn post(&self, path: &str) -> RequestBuilder {
        self.http.post(format!("{API_URL}{path}"))
    }

    pub(crate) fn put(&self, path: &str) -> RequestBuilder {
        self.http.put(format!("{API_URL}{path}"))
    }

    pub(crate) fn account_status(&self) -> RequestBuilder {
        self.get("account/status")
    }

    pub(crate) fn track(&self, id: &str) -> RequestBuilder {
        self.get(&format!("tracks/{}", escape(id)))
    }

    pub(crate) fn tracks(&self, ids: &[String]) -> RequestBuilder {
        self.post("tracks").form(&[
            ("track-ids", format!("{},", ids.join(","))),
            ("with-positions", "false".to_string()),
        ])
    }

    /// `nocorrect=false` keeps the service's spelling correction on.
    pub(crate) fn search(&self, text: &str, type_param: &str, page: u32) -> RequestBuilder {
        self.get(&format!(
            "search/?text={}&page={page}&type={type_param}&nocorrect=false",
            escape(text)
        ))
    }

    pub(crate) fn reacted_tracks(&self, account_uid: u64, reaction: Reaction) -> RequestBuilder {
        self.get(&format!(
            "users/{account_uid}/{}/tracks",
            reaction.path_segment()
        ))
    }

    /// Set a reaction to a track, or take it back.
    pub(crate) fn set_track_reaction(
        &self,
        account_uid: u64,
        track_id: &str,
        reaction: Reaction,
        toggle: Toggle,
    ) -> RequestBuilder {
        // The removal path has no `-multiple`.
        let verb = match toggle {
            Toggle::Add => "add-multiple",
            Toggle::Remove => "remove",
        };

        self.post(&format!(
            "users/{account_uid}/{}/tracks/{verb}",
            reaction.path_segment()
        ))
        .form(&[("track-ids", track_id)])
    }

    pub(crate) fn disliked_artists(&self, account_uid: u64) -> RequestBuilder {
        self.get(&format!("users/{account_uid}/dislikes/artists"))
    }

    /// Set a reaction to an artist, or take it back.
    pub(crate) fn set_artist_reaction(
        &self,
        account_uid: u64,
        artist_id: u64,
        reaction: Reaction,
        toggle: Toggle,
    ) -> RequestBuilder {
        let verb = match toggle {
            Toggle::Add => "add-multiple",
            Toggle::Remove => "remove",
        };

        self.post(&format!(
            "users/{account_uid}/{}/artists/{verb}",
            reaction.path_segment()
        ))
        .form(&[("artist-ids", artist_id)])
    }

    /// Like or unlike an album or a playlist.
    pub(crate) fn set_liked(
        &self,
        account_uid: u64,
        target: LikeTarget,
        toggle: Toggle,
    ) -> RequestBuilder {
        let verb = match toggle {
            Toggle::Add => "add",
            Toggle::Remove => "remove",
        };
        let (list, field, id) = match target {
            LikeTarget::Album(id) => ("albums", "album-ids", id.to_string()),
            LikeTarget::Playlist(id) => ("playlists", "playlist-ids", id.to_string()),
        };

        self.post(&format!("users/{account_uid}/likes/{list}/{verb}-multiple"))
            .form(&[(field, id)])
    }

    pub(crate) fn collection_sync(&self) -> RequestBuilder {
        let every_value = json!({ "allValuesRequired": true });

        self.post("collection/sync").json(&json!({
            "likedAlbums": every_value,
            "likedArtists": every_value,
            "likedPlaylists": every_value,
            "likedTracks": every_value,
        }))
    }

    pub(crate) fn artists(&self, ids: &[u64]) -> RequestBuilder {
        self.post("artists").form(&[("artist-ids", join(ids))])
    }

    pub(crate) fn albums(&self, ids: &[u64]) -> RequestBuilder {
        self.post("albums").form(&[("album-ids", join(ids))])
    }

    pub(crate) fn album_with_tracks(&self, id: u64) -> RequestBuilder {
        self.get(&format!("albums/{id}/with-tracks"))
    }

    pub(crate) fn own_playlists(&self, account_uid: u64) -> RequestBuilder {
        self.get(&format!("users/{account_uid}/playlists/list"))
    }

    pub(crate) fn playlists(&self, owner_uid: u64, kinds: &[u64]) -> RequestBuilder {
        self.get(&format!(
            "users/{owner_uid}/playlists?kinds={}&mixed=false&withTracks=false&richTracks=false",
            join(kinds)
        ))
    }

    pub(crate) fn playlist_with_tracks(&self, id: PlaylistId) -> RequestBuilder {
        self.get(&format!("users/{}/playlists/{}", id.owner_uid, id.kind))
    }

    pub(crate) fn create_playlist(&self, account_uid: u64, title: &str) -> RequestBuilder {
        self.post(&format!("users/{account_uid}/playlists/create"))
            .form(&[("title", title), ("visibility", "public")])
    }

    /// One block of the landing feed.
    pub(crate) fn landing(&self, block: &str) -> RequestBuilder {
        self.get(&format!("landing3?blocks={block}"))
    }

    pub(crate) fn genres(&self) -> RequestBuilder {
        self.get("genres")
    }

    pub(crate) fn stations(&self) -> RequestBuilder {
        self.get("rotor/stations/list")
    }

    pub(crate) fn station(&self, id: &StationId) -> RequestBuilder {
        self.get(&station_path(id, "info"))
    }

    pub(crate) fn station_tracks(
        &self,
        id: &StationId,
        last_track_id: Option<&str>,
    ) -> RequestBuilder {
        let mut path = station_path(id, "tracks?settings2=true");
        if let Some(id) = last_track_id {
            path.push_str("&queue=");
            path.push_str(&escape(id));
        }

        self.get(&path)
    }

    pub(crate) fn station_feedback(
        &self,
        id: &StationId,
        batch_id: Option<&str>,
    ) -> RequestBuilder {
        let mut path = station_path(id, "feedback");
        if let Some(batch_id) = batch_id {
            path.push_str("?batch-id=");
            path.push_str(&escape(batch_id));
        }

        self.post(&path)
    }

    pub(crate) fn station_settings(&self, id: &StationId) -> RequestBuilder {
        self.post(&station_path(id, "settings3"))
    }

    pub(crate) fn new_radio_session(&self) -> RequestBuilder {
        self.post("rotor/session/new")
    }

    pub(crate) fn radio_session_tracks(&self, id: &str) -> RequestBuilder {
        self.post(&format!("rotor/session/{}/tracks", escape(id)))
    }

    pub(crate) fn radio_session_feedback(&self, id: &str) -> RequestBuilder {
        self.post(&format!("rotor/session/{}/feedback", escape(id)))
    }

    pub(crate) fn wizard_status(&self, entry_point: Option<&str>) -> RequestBuilder {
        match entry_point {
            Some(entry_point) => self.get(&format!(
                "wizard3/is-need-to-pass?entryPoint={}",
                escape(entry_point)
            )),
            None => self.get("wizard3/is-need-to-pass"),
        }
    }

    pub(crate) fn wizard_initial_artists(&self) -> RequestBuilder {
        self.post("wizard3/initial-artists")
    }

    pub(crate) fn wizard_similar_artists(&self) -> RequestBuilder {
        self.post("wizard3/similar-artists")
    }

    pub(crate) fn wizard_similar_artists_by_tap(&self) -> RequestBuilder {
        self.post("wizard3/similar-artists-by-tap")
    }

    pub(crate) fn set_wizard_like(&self, toggle: Toggle) -> RequestBuilder {
        self.post(match toggle {
            Toggle::Add => "wizard3/like",
            Toggle::Remove => "wizard3/unlike",
        })
    }

    pub(crate) fn wizard_close(&self) -> RequestBuilder {
        self.put("wizard3/close")
    }

    /// Changes the account, although it is a GET.
    pub(crate) fn wizard_finish(&self) -> RequestBuilder {
        self.get("wizard3/finish")
    }

    pub(crate) fn download_info(&self, id: &str) -> RequestBuilder {
        self.get(&format!("tracks/{}/download-info", escape(id)))
    }

    /// Ask for a direct stream URL. `tier` is the service's name for a quality.
    pub(crate) fn file_info(
        &self,
        id: &str,
        tier: &str,
        codecs: &[&str],
        transport: Transport,
    ) -> RequestBuilder {
        self.http
            .get(file_info_url(id, tier, codecs, transport, unix_now()))
    }

    /// Where a track's lyrics are. Signed like `get-file-info`.
    pub(crate) fn lyrics(&self, id: &str, format: &str) -> RequestBuilder {
        self.http.get(lyrics_url(id, format, unix_now()))
    }

    pub(crate) fn similar_tracks(&self, id: &str) -> RequestBuilder {
        self.get(&format!("tracks/{}/similar", escape(id)))
    }

    pub(crate) fn search_suggest(&self, part: &str) -> RequestBuilder {
        self.get(&format!("search/suggest?part={}", escape(part)))
    }

    pub(crate) fn artist_tracks(&self, id: u64, page: u32, page_size: u32) -> RequestBuilder {
        self.get(&format!(
            "artists/{id}/tracks?page={page}&page-size={page_size}"
        ))
    }

    pub(crate) fn artist_albums(&self, id: u64, page: u32, page_size: u32) -> RequestBuilder {
        self.get(&format!(
            "artists/{id}/direct-albums?page={page}&page-size={page_size}&sort-by=year"
        ))
    }

    pub(crate) fn similar_artists(&self, id: u64) -> RequestBuilder {
        self.get(&format!("artists/{id}/similar"))
    }

    pub(crate) fn artist_overview(&self, id: u64) -> RequestBuilder {
        self.get(&format!("artists/{id}/brief-info"))
    }

    pub(crate) fn chart(&self, region: Option<&str>) -> RequestBuilder {
        match region {
            Some(region) => self.get(&format!("landing3/chart/{}", escape(region))),
            None => self.get("landing3/chart"),
        }
    }

    pub(crate) fn rename_playlist(&self, id: PlaylistId, title: &str) -> RequestBuilder {
        self.post(&format!(
            "users/{}/playlists/{}/name",
            id.owner_uid, id.kind
        ))
        .form(&[("value", title)])
    }

    pub(crate) fn playlist_visibility(&self, id: PlaylistId, value: &str) -> RequestBuilder {
        self.post(&format!(
            "users/{}/playlists/{}/visibility",
            id.owner_uid, id.kind
        ))
        .form(&[("value", value)])
    }

    pub(crate) fn delete_playlist(&self, id: PlaylistId) -> RequestBuilder {
        self.post(&format!(
            "users/{}/playlists/{}/delete",
            id.owner_uid, id.kind
        ))
    }

    /// Apply one edit to a playlist. `revision` is the revision the edit is based on:
    /// the service rejects an edit to a playlist that changed since.
    pub(crate) fn change_playlist(
        &self,
        id: PlaylistId,
        revision: u64,
        diff: &Value,
    ) -> RequestBuilder {
        self.post(&format!(
            "users/{}/playlists/{}/change-relative",
            id.owner_uid, id.kind
        ))
        .form(&[
            ("diff", diff.to_string()),
            ("revision", revision.to_string()),
        ])
    }

    /// Turn a `downloadInfoUrl` into a direct stream URL.
    pub(crate) async fn direct_link(&self, link_info_url: &str) -> Result<String, Error> {
        let xml = self
            .http
            .get(link_info_url)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;

        sign_direct_link(&xml)
            .ok_or_else(|| Error::MalformedResponse("the download info has no link".to_owned()))
    }
}

/// Build an HTTP client that gives up on a dead connection.
pub(crate) fn build_http_client(headers: HeaderMap) -> Result<reqwest::Client, Error> {
    build_http_client_with(headers, None)
}

/// [`build_http_client`], routed through `proxy` when given.
fn build_http_client_with(
    headers: HeaderMap,
    proxy: Option<reqwest::Proxy>,
) -> Result<reqwest::Client, Error> {
    let mut builder = reqwest::Client::builder()
        .default_headers(headers)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT);
    if let Some(proxy) = proxy {
        builder = builder.proxy(proxy);
    }

    Ok(builder.build()?)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// HMAC-SHA256 of `data` with the request-signing key.
fn sign(data: &str) -> impl AsRef<[u8]> {
    let mut mac = Hmac::<Sha256>::new_from_slice(FILE_INFO_KEY.as_bytes())
        // ohmyrust:allow PROD_UNWRAP reason="HMAC-SHA256 accepts keys of any length, new_from_slice cannot fail"
        .expect("HMAC accepts a key of any length");
    mac.update(data.as_bytes());

    mac.finalize().into_bytes()
}

fn lyrics_url(id: &str, format: &str, timestamp: u64) -> Url {
    let sign = STANDARD.encode(sign(&format!("{id}{timestamp}")));

    Url::parse_with_params(
        &format!("{API_URL}tracks/{}/lyrics", escape(id)),
        [
            ("format", format),
            ("timeStamp", timestamp.to_string().as_str()),
            ("sign", &sign),
        ],
    )
    // ohmyrust:allow PROD_UNWRAP reason="API_URL is a valid constant and the id is escaped, parsing cannot fail"
    .expect("the base URL is valid")
}

fn station_path(id: &StationId, rest: &str) -> String {
    format!("rotor/station/{}/{rest}", escape(&id.to_string()))
}

/// Escape a value for a URL path or query, so that `/`, `&` or `#` in it does not
/// change the request.
fn escape(text: &str) -> String {
    utf8_percent_encode(text, &ESCAPED).to_string()
}

/// The client identification header the service expects, with no
/// `Authorization`.
pub(crate) fn client_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("X-Yandex-Music-Client", HeaderValue::from_static(CLIENT_ID));

    headers
}

/// Send a request and decode the whole body.
///
/// The HTTP status is reported only when the body does not decode, because the
/// envelope carries a more precise error, such as `session-expired`.
pub(crate) async fn fetch_json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Error> {
    let response = request.send().await?;
    let status = response.status();

    let body = response.bytes().await?;

    decode(&body).map_err(|error| {
        if status.is_success() {
            Error::MalformedResponse(error.to_string())
        } else {
            Error::Status(status)
        }
    })
}

/// Decodes through a [`Value`], because the service sometimes sends a key twice in
/// one object, which a derived `Deserialize` rejects.
fn decode<T: DeserializeOwned>(body: &[u8]) -> serde_json::Result<T> {
    serde_json::from_slice::<Value>(body).and_then(serde_json::from_value)
}

/// Send a request and take the result out of its envelope. `subject` names the
/// request in the error message.
pub(crate) async fn fetch<T: DeserializeOwned>(
    request: RequestBuilder,
    subject: &str,
) -> Result<T, Error> {
    fetch_json::<Envelope<T>>(request)
        .await?
        .into_result(subject)
}

fn join(ids: &[u64]) -> String {
    ids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn file_info_url(
    id: &str,
    tier: &str,
    codecs: &[&str],
    transport: Transport,
    timestamp: u64,
) -> Url {
    let transport = transport.param();
    let sign = STANDARD_NO_PAD.encode(sign(&format!(
        "{timestamp}{id}{tier}{}{transport}",
        codecs.concat()
    )));

    Url::parse_with_params(
        &format!("{API_URL}get-file-info"),
        [
            ("ts", timestamp.to_string().as_str()),
            ("trackId", id),
            ("quality", tier),
            ("codecs", &codecs.join(",")),
            ("transports", transport),
            ("sign", &sign),
        ],
    )
    // ohmyrust:allow PROD_UNWRAP reason="API_URL is a valid constant and params are percent-encoded, parsing cannot fail"
    .expect("the base URL is valid")
}

/// Build the signed MP3 URL from the XML a `downloadInfoUrl` answers with.
fn sign_direct_link(xml: &str) -> Option<String> {
    let host = xml_text(xml, "host")?;
    let path = xml_text(xml, "path")?;
    let ts = xml_text(xml, "ts")?;
    let s = xml_text(xml, "s")?;

    let sign = md5::compute(format!("{DIRECT_LINK_SALT}{}{s}", path.strip_prefix('/')?));

    Some(format!("https://{host}/get-mp3/{sign:x}/{ts}{path}"))
}

/// The text of the first `<tag>`. Enough for this one flat document, whose values
/// need no unescaping.
fn xml_text<'xml>(xml: &'xml str, tag: &str) -> Option<&'xml str> {
    let (_, rest) = xml.split_once(&format!("<{tag}>"))?;
    let (text, _) = rest.split_once(&format!("</{tag}>"))?;

    Some(text.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(request: RequestBuilder) -> String {
        let request = request.build().expect("a valid request");
        let body = request
            .body()
            .and_then(|body| body.as_bytes())
            .map(|body| String::from_utf8_lossy(body).into_owned())
            .unwrap_or_default();

        format!(
            "{} {} {body}",
            request.method(),
            request.url().as_str().trim_start_matches(API_URL)
        )
        .trim_end()
        .to_string()
    }

    fn endpoints() -> Endpoints {
        Endpoints::new(None, None).expect("built")
    }

    #[test]
    fn track_lists_are_edited_at_their_own_paths() {
        let edit =
            |reaction, toggle| sent(endpoints().set_track_reaction(1, "2", reaction, toggle));

        assert_eq!(
            edit(Reaction::Like, Toggle::Add),
            "POST users/1/likes/tracks/add-multiple track-ids=2"
        );
        assert_eq!(
            edit(Reaction::Like, Toggle::Remove),
            "POST users/1/likes/tracks/remove track-ids=2"
        );
        assert_eq!(
            edit(Reaction::Dislike, Toggle::Add),
            "POST users/1/dislikes/tracks/add-multiple track-ids=2"
        );
        assert_eq!(
            edit(Reaction::Dislike, Toggle::Remove),
            "POST users/1/dislikes/tracks/remove track-ids=2"
        );
    }

    #[test]
    fn artist_reactions_are_edited_at_their_own_paths() {
        let edit = |reaction, toggle| sent(endpoints().set_artist_reaction(1, 2, reaction, toggle));

        assert_eq!(
            edit(Reaction::Like, Toggle::Add),
            "POST users/1/likes/artists/add-multiple artist-ids=2"
        );
        assert_eq!(
            edit(Reaction::Dislike, Toggle::Remove),
            "POST users/1/dislikes/artists/remove artist-ids=2"
        );
    }

    #[test]
    fn albums_and_playlists_are_liked_at_their_own_paths() {
        assert_eq!(
            sent(endpoints().set_liked(1, LikeTarget::Album(2), Toggle::Add)),
            "POST users/1/likes/albums/add-multiple album-ids=2"
        );
        assert_eq!(
            sent(endpoints().set_liked(
                1,
                LikeTarget::Playlist(PlaylistId {
                    owner_uid: 2,
                    kind: 3
                }),
                Toggle::Remove
            )),
            "POST users/1/likes/playlists/remove-multiple playlist-ids=2%3A3"
        );
    }

    #[test]
    fn a_search_is_escaped() {
        assert_eq!(
            sent(endpoints().search("drum & bass #1 ё", "track", 7)),
            "GET search/?text=drum%20%26%20bass%20%231%20%D1%91&page=7&type=track&nocorrect=false"
        );
    }

    #[test]
    fn an_id_cannot_change_the_request() {
        assert_eq!(
            sent(endpoints().track("1/../2?a=b#c")),
            "GET tracks/1%2F..%2F2%3Fa%3Db%23c"
        );
        assert_eq!(
            sent(endpoints().station_tracks(&StationId::my_wave(), Some("1:2&x=y"))),
            "GET rotor/station/user:onyourwave/tracks?settings2=true&queue=1:2%26x%3Dy"
        );
        assert_eq!(
            sent(endpoints().station_feedback(&StationId::my_wave(), Some("a&b"))),
            "POST rotor/station/user:onyourwave/feedback?batch-id=a%26b"
        );
        assert_eq!(
            sent(endpoints().station(&StationId::genre("a/b?c"))),
            "GET rotor/station/genre:a%2Fb%3Fc/info"
        );
        assert_eq!(
            sent(endpoints().radio_session_tracks("../x")),
            "POST rotor/session/..%2Fx/tracks"
        );
    }

    #[test]
    fn the_wizard_has_its_own_paths_and_methods() {
        let endpoints = endpoints();

        assert_eq!(
            sent(endpoints.wizard_status(None)),
            "GET wizard3/is-need-to-pass"
        );
        assert_eq!(
            sent(endpoints.wizard_status(Some("RELOGIN"))),
            "GET wizard3/is-need-to-pass?entryPoint=RELOGIN"
        );
        assert_eq!(
            sent(endpoints.wizard_initial_artists()),
            "POST wizard3/initial-artists"
        );
        assert_eq!(
            sent(endpoints.wizard_similar_artists()),
            "POST wizard3/similar-artists"
        );
        assert_eq!(
            sent(endpoints.wizard_similar_artists_by_tap()),
            "POST wizard3/similar-artists-by-tap"
        );
        assert_eq!(
            sent(endpoints.set_wizard_like(Toggle::Add)),
            "POST wizard3/like"
        );
        assert_eq!(
            sent(endpoints.set_wizard_like(Toggle::Remove)),
            "POST wizard3/unlike"
        );
        assert_eq!(sent(endpoints.wizard_close()), "PUT wizard3/close");
        assert_eq!(sent(endpoints.wizard_finish()), "GET wizard3/finish");
    }

    #[test]
    fn a_chart_is_local_unless_a_region_is_named() {
        assert_eq!(sent(endpoints().chart(None)), "GET landing3/chart");
        assert_eq!(
            sent(endpoints().chart(Some("a/b"))),
            "GET landing3/chart/a%2Fb"
        );
    }

    #[test]
    fn batches_are_sent_as_one_form_field() {
        assert_eq!(
            sent(endpoints().albums(&[1, 2])),
            "POST albums album-ids=1%2C2"
        );
        assert_eq!(
            sent(endpoints().artists(&[1, 2])),
            "POST artists artist-ids=1%2C2"
        );
        assert_eq!(
            sent(endpoints().tracks(&["1".to_string(), "2".to_string()])),
            "POST tracks track-ids=1%2C2%2C&with-positions=false"
        );
    }

    #[test]
    fn a_key_sent_twice_does_not_fail_the_response() {
        let tracks: Vec<crate::track::WireTrack> =
            decode(br#"[{"id":1,"title":"a","albums":[{"id":2}],"albums":[{"id":2}]}]"#)
                .expect("readable");

        assert_eq!(
            tracks[0].to_titled_track().and_then(|track| track.album_id),
            Some(2)
        );
    }

    #[test]
    fn a_token_that_is_no_header_value_is_refused() {
        assert!(matches!(
            Endpoints::new(Some(&AccessToken::new("a\nb")), None),
            Err(Error::InvalidCredentials)
        ));
    }

    #[test]
    fn the_file_info_request_is_signed() {
        assert_eq!(
            file_info_url(
                "99887766",
                "lossless",
                CODECS,
                Transport::Raw,
                1_798_122_748
            )
            .as_str(),
            "https://api.music.yandex.net/get-file-info?ts=1798122748&trackId=99887766&quality=lossless&codecs=mp3%2Caac-mp4&transports=raw&sign=4BgyvHAXFXacsZDZLpJTmsarfl%2BngtCXglcEjE39Dao"
        );
    }

    #[test]
    fn the_direct_link_is_signed() {
        let xml = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<download-info>\
                   <host>s1.example.net</host><path>/rmusic/U2Fsd/track.mp3</path>\
                   <ts>0005f1</ts><region>-1</region><s>0a1b2c3d</s></download-info>";

        assert_eq!(
            sign_direct_link(xml).as_deref(),
            Some(
                "https://s1.example.net/get-mp3/fee1065fe659a08c42edc8242beadadb/0005f1/rmusic/U2Fsd/track.mp3"
            )
        );
        assert_eq!(sign_direct_link("<html></html>"), None);
    }
}
