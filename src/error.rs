use std::io;

use reqwest::StatusCode;

/// Everything this crate can fail with.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The credentials or token were rejected.
    #[error("the account credentials were rejected")]
    InvalidCredentials,

    /// The token was valid once and no longer is.
    #[error("the session has expired")]
    SessionExpired,

    /// The user declined the sign-in request.
    #[error("the sign-in request was denied")]
    SignInDenied,

    /// The sign-in request was not confirmed before it timed out.
    #[error("the sign-in request expired before it was confirmed")]
    SignInExpired,

    /// The request needs a token and this client has none, so it was not sent.
    #[error("this request requires a signed-in account")]
    AccountRequired,

    /// The request needs the account id, which is not known yet, so it was not sent.
    /// Call [`crate::Client::account`] first.
    #[error("the account id is not known yet, so read the account first")]
    AccountNotLoaded,

    /// The service could not be reached, or the connection failed.
    #[error("the service could not be reached")]
    Network(#[source] reqwest::Error),

    /// The service answered with an HTTP error and no further explanation.
    #[error("the service answered {0}")]
    Status(StatusCode),

    /// The service reported an error by name.
    #[error("the service reported an error: {0}")]
    Service(String),

    /// The service answered with something this crate cannot read.
    #[error("the response could not be read: {0}")]
    MalformedResponse(String),

    /// The service has no such thing.
    #[error("{0} was not found")]
    NotFound(String),

    /// An argument was refused before any request was sent.
    #[error("{0}")]
    InvalidArgument(&'static str),

    /// The configuration is missing or unusable. See `.env.example`.
    #[error("{0}")]
    Configuration(String),

    /// This crate's network runtime could not start, or stopped before the request
    /// completed.
    #[error("the network runtime failed")]
    Runtime(#[source] io::Error),

    /// A live connection, such as Ynison, is down or ended.
    #[error("the live connection is down: {0}")]
    Disconnected(String),
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            Self::Status(status)
        } else if error.is_decode() {
            Self::MalformedResponse(error.to_string())
        } else if error.is_builder() {
            Self::Configuration(format!("the request could not be built: {error}"))
        } else {
            Self::Network(error)
        }
    }
}

impl Error {
    /// Map the name of an error the service reported.
    pub(crate) fn from_service_name(name: &str) -> Self {
        match name {
            "session-expired" => Self::SessionExpired,
            "not-authorized" | "unauthorized" => Self::InvalidCredentials,
            other => Self::Service(other.to_owned()),
        }
    }
}

/// Why sign-in failed, in terms to show the user.
///
/// Unlike [`Error`], this is `Copy` and comparable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignInFailure {
    /// The credentials or token were rejected.
    InvalidCredentials,
    /// The session or the sign-in request expired.
    Expired,
    /// The user declined the sign-in request.
    Denied,
    /// The service could not be reached.
    Network,
    /// The service answered with a failure.
    Service,
    /// Required configuration is missing.
    Configuration,
}

impl SignInFailure {
    /// A sentence to show the user.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidCredentials => "That account could not be signed in. Try again.",
            Self::Expired => "The sign-in request timed out. Start it again.",
            Self::Denied => "The sign-in request was declined.",
            Self::Network => "No connection to the service. Check your network and retry.",
            Self::Service => "The service is not responding correctly. Try again later.",
            Self::Configuration => {
                "Sign-in is not configured. Set YM_CLIENT_ID and YM_CLIENT_SECRET."
            }
        }
    }

    /// Whether trying again could help.
    #[must_use]
    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::Network | Self::Service | Self::Expired)
    }
}

impl From<&Error> for SignInFailure {
    fn from(error: &Error) -> Self {
        match error {
            Error::InvalidCredentials => Self::InvalidCredentials,
            Error::SessionExpired | Error::SignInExpired => Self::Expired,
            Error::SignInDenied => Self::Denied,
            Error::Network(_) | Error::Disconnected(_) => Self::Network,
            Error::Configuration(_) => Self::Configuration,
            Error::AccountRequired
            | Error::AccountNotLoaded
            | Error::Status(_)
            | Error::Service(_)
            | Error::MalformedResponse(_)
            | Error::NotFound(_)
            | Error::InvalidArgument(_)
            | Error::Runtime(_) => Self::Service,
        }
    }
}

impl From<Error> for SignInFailure {
    fn from(error: Error) -> Self {
        Self::from(&error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_and_credential_failures_read_differently() {
        assert_ne!(
            SignInFailure::Network.message(),
            SignInFailure::InvalidCredentials.message()
        );
    }

    #[test]
    fn every_failure_has_a_message() {
        let all = [
            SignInFailure::InvalidCredentials,
            SignInFailure::Expired,
            SignInFailure::Denied,
            SignInFailure::Network,
            SignInFailure::Service,
            SignInFailure::Configuration,
        ];

        for failure in all {
            assert!(!failure.message().is_empty(), "{failure:?} has no message");
        }
    }

    #[test]
    fn bad_credentials_are_not_retryable_but_the_network_is() {
        assert!(!SignInFailure::InvalidCredentials.is_retryable());
        assert!(SignInFailure::Network.is_retryable());
    }

    #[test]
    fn a_rejected_token_maps_to_expired_not_a_network_failure() {
        let error = Error::SessionExpired;

        assert_eq!(SignInFailure::from(&error), SignInFailure::Expired);
    }
}
