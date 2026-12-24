use std::fmt;
use std::time::Duration;

use crate::config::{load_dotenv, optional_var};
use crate::error::Error;

/// An OAuth access token. `Debug` does not print it.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken(String);

impl AccessToken {
    /// Wrap a raw token.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Read `YM_TOKEN`, without surrounding whitespace. `None` when it is unset or
    /// blank.
    ///
    /// With the `dotenv` feature, a `.env` file is loaded first if present. A
    /// variable that is already set wins over the file.
    pub fn from_env() -> Result<Option<Self>, Error> {
        load_dotenv()?;

        Ok(optional_var("YM_TOKEN")?.map(|value| Self::new(value.trim())))
    }

    /// The raw token.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether the token is empty or only whitespace.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessToken(<redacted>)")
    }
}

impl fmt::Display for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Gets a new access token when the old one expires. `Debug` does not print it.
#[derive(Clone, PartialEq, Eq)]
pub struct RefreshToken(String);

impl RefreshToken {
    /// Wrap a raw refresh token.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The raw refresh token.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RefreshToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RefreshToken(<redacted>)")
    }
}

/// What a sign-in or a refresh yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenGrant {
    /// The token to build a [`crate::Client`] with.
    pub access: AccessToken,
    /// The token for [`crate::DeviceFlow::refresh`], when the service gave one.
    pub refresh: Option<RefreshToken>,
    /// How long the access token lasts from now, when the service said.
    pub expires_in: Option<Duration>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "y0_AgAAAABsecretvalue";

    #[test]
    fn debug_does_not_leak_the_token() {
        let token = AccessToken::new(SECRET);
        let rendered = format!("{token:?}");

        assert!(!rendered.contains(SECRET));
        assert_eq!(rendered, "AccessToken(<redacted>)");
    }

    #[test]
    fn a_grant_leaks_neither_token() {
        let grant = TokenGrant {
            access: AccessToken::new(SECRET),
            refresh: Some(RefreshToken::new(SECRET)),
            expires_in: None,
        };

        assert!(!format!("{grant:?}").contains(SECRET));
    }

    #[test]
    fn display_does_not_leak_the_token() {
        let token = AccessToken::new(SECRET);

        assert!(!format!("{token}").contains(SECRET));
    }

    #[test]
    fn nested_debug_does_not_leak_the_token() {
        #[derive(Debug)]
        struct Session {
            // Read only through `Debug`, which dead-code analysis ignores.
            #[expect(dead_code)]
            token: AccessToken,
        }

        let session = Session {
            token: AccessToken::new(SECRET),
        };

        assert!(!format!("{session:?}").contains(SECRET));
    }

    #[test]
    fn blank_tokens_are_detected() {
        assert!(AccessToken::new("   ").is_blank());
        assert!(!AccessToken::new(SECRET).is_blank());
    }
}
