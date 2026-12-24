//! Sign-in with the OAuth Device Authorization Grant (RFC 8628).
//!
//! The access token expires. [`DeviceFlow::refresh`] gets a new one without the user.

use std::fmt;
use std::future::Future;
use std::time::Duration;

use reqwest::header::HeaderMap;
use serde::Deserialize;

use crate::config::Config;
use crate::endpoints::build_http_client;
use crate::error::Error;
use crate::runtime::run_on_runtime;
use crate::token::{AccessToken, RefreshToken, TokenGrant};

const DEVICE_CODE_URL: &str = "https://oauth.yandex.ru/device/code";
const TOKEN_URL: &str = "https://oauth.yandex.ru/token";

/// Used when the service does not state a usable interval.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);

/// Used when the service does not state a lifetime.
const DEFAULT_LIFETIME: Duration = Duration::from_mins(10);

/// How much RFC 8628 adds to the interval for every `slow_down`.
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// A started sign-in: what to show the user, and how to poll.
#[derive(Clone)]
pub struct DeviceGrant {
    device_code: String,
    /// The short code the user types into the verification page.
    pub user_code: String,
    /// Where the user confirms the request.
    pub verification_url: String,
    /// The minimum time between polls.
    pub interval: Duration,
    /// How long the user has to confirm.
    pub expires_in: Duration,
}

/// Redacts the device code, which identifies this attempt to the service.
impl fmt::Debug for DeviceGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceGrant")
            .field("device_code", &"<redacted>")
            .field("user_code", &self.user_code)
            .field("verification_url", &self.verification_url)
            .field("interval", &self.interval)
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// The outcome of a single poll.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum GrantStatus {
    /// The user has not confirmed yet.
    Pending,
    /// The user has not confirmed yet, and the service wants 5 more seconds between
    /// this and all later polls.
    SlowDown,
    /// The user confirmed, and these are the tokens.
    Granted(TokenGrant),
}

/// Signs in without handling the account's credentials.
///
/// The user confirms on the Yandex page, so a second factor works too.
#[derive(Debug, Clone)]
pub struct DeviceFlow {
    http: reqwest::Client,
    config: Config,
    device_id: String,
}

impl DeviceFlow {
    /// A flow with its own HTTP client.
    pub fn new(config: Config) -> Result<Self, Error> {
        Ok(Self::with_http_client(
            build_http_client(HeaderMap::new())?,
            config,
        ))
    }

    /// A flow that sends its requests through `http`.
    #[must_use]
    pub fn with_http_client(http: reqwest::Client, config: Config) -> Self {
        Self {
            http,
            config,
            device_id: random_device_id(),
        }
    }

    /// The device id sent when sign-in starts.
    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// Start sign-in.
    pub async fn begin(&self) -> Result<DeviceGrant, Error> {
        let request = self.http.post(DEVICE_CODE_URL).form(&[
            ("client_id", self.config.client_id.as_str()),
            ("device_id", &self.device_id),
            ("device_name", &self.config.device_name),
        ]);

        run_on_runtime(async move {
            let response = request.send().await?;
            if !response.status().is_success() {
                return Err(OAuthError::read(response).await.into());
            }

            Ok(response.json::<DeviceCodeResponse>().await?.into())
        })
        .await?
    }

    /// Ask once whether the user has confirmed.
    pub async fn poll_once(&self, grant: &DeviceGrant) -> Result<GrantStatus, Error> {
        let request = self.http.post(TOKEN_URL).form(&[
            ("grant_type", "device_code"),
            ("code", &grant.device_code),
            ("client_id", &self.config.client_id),
            ("client_secret", self.config.expose_client_secret()),
        ]);

        run_on_runtime(async move {
            let response = request.send().await?;
            if !response.status().is_success() {
                return OAuthError::read(response).await.into_status();
            }

            let body: TokenResponse = response.json().await?;
            Ok(GrantStatus::Granted(body.into()))
        })
        .await?
    }

    /// Poll until the user confirms, the grant expires, or a request fails.
    ///
    /// `sleep` is the caller's timer, for example `tokio::time::sleep`.
    pub async fn poll_until_granted<S>(
        &self,
        grant: &DeviceGrant,
        sleep: impl Fn(Duration) -> S,
    ) -> Result<TokenGrant, Error>
    where
        S: Future<Output = ()>,
    {
        poll_until_granted(grant, sleep, || self.poll_once(grant)).await
    }

    /// Get a new access token without the user.
    ///
    /// Fails with [`Error::InvalidCredentials`] when the refresh token is no longer
    /// valid, so the user has to sign in again. The answer can carry a new refresh
    /// token. When it does not, it carries `token`, which is still valid.
    pub async fn refresh(&self, token: &RefreshToken) -> Result<TokenGrant, Error> {
        let request = self.http.post(TOKEN_URL).form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", token.expose()),
            ("client_id", &self.config.client_id),
            ("client_secret", self.config.expose_client_secret()),
        ]);

        let mut grant = run_on_runtime(async move {
            let response = request.send().await?;
            if !response.status().is_success() {
                return Err(OAuthError::read(response).await.into());
            }

            Ok::<TokenGrant, Error>(response.json::<TokenResponse>().await?.into())
        })
        .await??;
        grant.refresh.get_or_insert_with(|| token.clone());

        Ok(grant)
    }
}

/// The polling loop, apart from the requests so that it can be tested.
async fn poll_until_granted<S, P>(
    grant: &DeviceGrant,
    sleep: impl Fn(Duration) -> S,
    poll: impl Fn() -> P,
) -> Result<TokenGrant, Error>
where
    S: Future<Output = ()>,
    P: Future<Output = Result<GrantStatus, Error>>,
{
    let mut interval = grant.interval;
    let mut waited = Duration::ZERO;

    while waited < grant.expires_in {
        sleep(interval).await;
        waited += interval;

        match poll().await? {
            GrantStatus::Granted(tokens) => return Ok(tokens),
            GrantStatus::Pending => {}
            GrantStatus::SlowDown => interval += SLOW_DOWN_STEP,
        }
    }

    Err(Error::SignInExpired)
}

/// Why the OAuth server refused a request.
#[derive(Debug)]
enum OAuthError {
    /// The error name from the body.
    Named(String),
    /// The body had no readable error.
    Status(reqwest::StatusCode),
}

impl OAuthError {
    async fn read(response: reqwest::Response) -> Self {
        let status = response.status();

        response
            .json::<OAuthErrorResponse>()
            .await
            .map_or(Self::Status(status), |body| Self::Named(body.error))
    }

    /// Two of the errors mean that polling should go on.
    fn into_status(self) -> Result<GrantStatus, Error> {
        match self {
            Self::Named(name) if name == "authorization_pending" => Ok(GrantStatus::Pending),
            Self::Named(name) if name == "slow_down" => Ok(GrantStatus::SlowDown),
            other => Err(other.into()),
        }
    }
}

impl From<OAuthError> for Error {
    fn from(error: OAuthError) -> Self {
        let name = match error {
            OAuthError::Named(name) => name,
            OAuthError::Status(status) => return Self::Status(status),
        };

        match name.as_str() {
            "authorization_expired" | "expired_token" => Self::SignInExpired,
            "access_denied" => Self::SignInDenied,
            "invalid_grant" => Self::InvalidCredentials,
            "invalid_client" | "unauthorized_client" => Self::Configuration(
                "the OAuth client was rejected, so check YM_CLIENT_ID and YM_CLIENT_SECRET"
                    .to_owned(),
            ),
            _ => Self::Service(name),
        }
    }
}

/// A random id without a `rand` dependency. It has to be unique, not
/// cryptographically strong.
fn random_device_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher as _, Hasher as _};

    let high = RandomState::new().build_hasher().finish();
    let low = RandomState::new().build_hasher().finish();

    format!("{high:016x}{low:016x}")
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_url: String,
    interval: Option<u64>,
    expires_in: Option<u64>,
}

impl From<DeviceCodeResponse> for DeviceGrant {
    fn from(body: DeviceCodeResponse) -> Self {
        Self {
            device_code: body.device_code,
            user_code: body.user_code,
            verification_url: body.verification_url,
            // Polling with no pause would never reach the expiry.
            interval: body
                .interval
                .filter(|seconds| *seconds > 0)
                .map_or(DEFAULT_INTERVAL, Duration::from_secs),
            expires_in: body
                .expires_in
                .map_or(DEFAULT_LIFETIME, Duration::from_secs),
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

impl From<TokenResponse> for TokenGrant {
    fn from(body: TokenResponse) -> Self {
        Self {
            access: AccessToken::new(body.access_token),
            refresh: body
                .refresh_token
                .filter(|token| !token.trim().is_empty())
                .map(RefreshToken::new),
            expires_in: body.expires_in.map(Duration::from_secs),
        }
    }
}

#[derive(Deserialize)]
struct OAuthErrorResponse {
    error: String,
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::future::ready;

    use super::*;

    fn grant(interval: u64, expires_in: u64) -> DeviceGrant {
        DeviceGrant {
            device_code: "super-secret-device-code".to_owned(),
            user_code: "abcd-efgh".to_owned(),
            verification_url: "https://ya.ru/device".to_owned(),
            interval: Duration::from_secs(interval),
            expires_in: Duration::from_secs(expires_in),
        }
    }

    /// Answers the polls from `answers`, then keeps answering `Pending`. Returns the
    /// outcome and the seconds slept before each poll.
    async fn poll_with(
        grant: &DeviceGrant,
        answers: Vec<GrantStatus>,
    ) -> (Result<TokenGrant, Error>, Vec<u64>) {
        let answers = RefCell::new(answers.into_iter());
        let slept = RefCell::new(Vec::new());

        let result = poll_until_granted(
            grant,
            |pause| {
                slept.borrow_mut().push(pause.as_secs());
                ready(())
            },
            || {
                ready(Ok(answers
                    .borrow_mut()
                    .next()
                    .unwrap_or(GrantStatus::Pending)))
            },
        )
        .await;

        (result, slept.into_inner())
    }

    #[test]
    fn device_ids_are_unique_and_the_right_shape() {
        let a = random_device_id();
        let b = random_device_id();

        assert_ne!(a, b);
        // Yandex accepts 6-50 characters for device_id.
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn the_grant_debug_does_not_leak_the_device_code() {
        let rendered = format!("{:?}", grant(5, 300));

        assert!(!rendered.contains("super-secret-device-code"));
        assert!(rendered.contains("abcd-efgh"));
    }

    #[tokio::test]
    async fn polling_stops_at_expiry() {
        let (result, slept) = poll_with(&grant(5, 15), Vec::new()).await;

        assert!(matches!(result, Err(Error::SignInExpired)));
        assert_eq!(slept, [5, 5, 5]);
    }

    #[tokio::test]
    async fn a_confirmed_grant_yields_a_token() {
        let granted = GrantStatus::Granted(TokenGrant {
            access: AccessToken::new("granted-token"),
            refresh: None,
            expires_in: None,
        });
        let answers = vec![GrantStatus::Pending, GrantStatus::Pending, granted];

        let (result, slept) = poll_with(&grant(1, 600), answers).await;

        assert_eq!(
            result.expect("the grant was confirmed").access.expose(),
            "granted-token"
        );
        assert_eq!(slept.len(), 3);
    }

    #[tokio::test]
    async fn slowing_down_lengthens_every_later_pause() {
        let answers = vec![GrantStatus::SlowDown, GrantStatus::Pending];

        let (_, slept) = poll_with(&grant(5, 30), answers).await;

        assert_eq!(slept, [5, 10, 10, 10]);
    }

    #[tokio::test]
    async fn a_failed_poll_ends_the_sign_in() {
        let polls = Cell::new(0);

        let result = poll_until_granted(
            &grant(1, 600),
            |_| ready(()),
            || {
                polls.set(polls.get() + 1);
                ready(Err(Error::SignInDenied))
            },
        )
        .await;

        assert!(matches!(result, Err(Error::SignInDenied)));
        assert_eq!(polls.get(), 1);
    }

    #[test]
    fn oauth_errors_are_mapped_by_name() {
        let status = |name: &str| OAuthError::Named(name.to_owned()).into_status();

        assert!(matches!(
            status("authorization_pending"),
            Ok(GrantStatus::Pending)
        ));
        assert!(matches!(status("slow_down"), Ok(GrantStatus::SlowDown)));
        assert!(matches!(status("expired_token"), Err(Error::SignInExpired)));
        assert!(matches!(status("access_denied"), Err(Error::SignInDenied)));
        assert!(matches!(
            status("invalid_client"),
            Err(Error::Configuration(_))
        ));
        assert!(matches!(status("odd"), Err(Error::Service(name)) if name == "odd"));
    }

    #[test]
    fn the_refresh_token_and_the_expiry_are_optional() {
        let read = |body: &str| -> TokenGrant {
            serde_json::from_str::<TokenResponse>(body)
                .expect("a readable answer")
                .into()
        };

        let full = read(r#"{"access_token":"a","refresh_token":"r","expires_in":60}"#);
        assert_eq!(full.access.expose(), "a");
        assert_eq!(full.refresh, Some(RefreshToken::new("r")));
        assert_eq!(full.expires_in, Some(Duration::from_secs(60)));

        let bare = read(r#"{"access_token":"a","refresh_token":""}"#);
        assert_eq!((bare.refresh, bare.expires_in), (None, None));
    }

    #[test]
    fn a_zero_interval_is_replaced() {
        let body = r#"{"device_code":"d","user_code":"u","verification_url":"v","interval":0}"#;
        let grant: DeviceGrant = serde_json::from_str::<DeviceCodeResponse>(body)
            .expect("a readable answer")
            .into();

        assert_eq!(grant.interval, DEFAULT_INTERVAL);
        assert_eq!(grant.expires_in, DEFAULT_LIFETIME);
    }
}
