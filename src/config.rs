use std::env::{self, VarError};
use std::fmt;

use crate::error::Error;

/// The name shown to the user on Yandex's device-confirmation page.
pub const DEFAULT_DEVICE_NAME: &str = "ya-music";

/// The OAuth client used for sign-in.
///
/// This crate does not include a client id and secret. See `.env.example`.
#[derive(Clone)]
pub struct Config {
    /// The OAuth client id.
    pub client_id: String,
    client_secret: String,
    /// The name shown on Yandex's confirmation page.
    pub device_name: String,
}

impl Config {
    /// Build a config from explicit values.
    pub fn new(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            device_name: DEFAULT_DEVICE_NAME.to_owned(),
        }
    }

    /// Read `YM_CLIENT_ID`, `YM_CLIENT_SECRET` and the optional `YM_DEVICE_NAME`. A
    /// blank variable counts as unset.
    ///
    /// With the `dotenv` feature, a `.env` file is loaded first if present.
    pub fn from_env() -> Result<Self, Error> {
        load_dotenv()?;

        Ok(Self {
            client_id: required_var("YM_CLIENT_ID")?,
            client_secret: required_var("YM_CLIENT_SECRET")?,
            device_name: optional_var("YM_DEVICE_NAME")?
                .unwrap_or_else(|| DEFAULT_DEVICE_NAME.to_owned()),
        })
    }

    /// The OAuth client secret.
    #[must_use]
    pub fn expose_client_secret(&self) -> &str {
        &self.client_secret
    }
}

/// Redacts the secret.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .field("device_name", &self.device_name)
            .finish()
    }
}

/// Load a `.env` file. A missing one is fine, but one that cannot be read is not.
#[cfg(feature = "dotenv")]
pub(crate) fn load_dotenv() -> Result<(), Error> {
    match dotenvy::dotenv() {
        Err(error) if !error.not_found() => Err(Error::Configuration(format!(
            "the .env file could not be loaded: {error}"
        ))),
        _ => Ok(()),
    }
}

/// Without the `dotenv` feature there is nothing to load.
#[cfg(not(feature = "dotenv"))]
#[allow(clippy::unnecessary_wraps)]
pub(crate) const fn load_dotenv() -> Result<(), Error> {
    Ok(())
}

/// The variable's value. A blank one counts as unset.
pub(crate) fn optional_var(name: &str) -> Result<Option<String>, Error> {
    match env::var(name) {
        Ok(value) => Ok(Some(value).filter(|value| !value.trim().is_empty())),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(Error::Configuration(format!(
            "the environment variable {name} is not valid Unicode"
        ))),
    }
}

fn required_var(name: &str) -> Result<String, Error> {
    optional_var(name)?
        .ok_or_else(|| Error::Configuration(format!("the environment variable {name} is not set")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_config_uses_the_default_device_name() {
        let config = Config::new("id", "secret");

        assert_eq!(config.device_name, DEFAULT_DEVICE_NAME);
        assert_eq!(config.client_id, "id");
    }

    #[test]
    fn debug_does_not_leak_the_client_secret() {
        let config = Config::new("id", "s3cr3t-client-secret");

        assert!(!format!("{config:?}").contains("s3cr3t-client-secret"));
    }
}
