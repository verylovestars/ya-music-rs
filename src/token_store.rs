use keyring::{Entry, Error as KeyringError};

use crate::token::AccessToken;

const ENTRY_NAME: &str = "oauth-access-token";

/// Why the OS keychain could not be used.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TokenStoreError {
    /// The platform has no usable keychain, or it could not be opened.
    #[error("the system keychain is unavailable")]
    Unavailable(#[source] KeyringError),

    /// The keychain rejected this operation.
    #[error("the system keychain refused the operation")]
    Refused(#[source] KeyringError),
}

/// Keeps the access token in the OS keychain.
#[derive(Debug, Clone)]
pub struct TokenStore {
    service: String,
}

impl TokenStore {
    /// A store under `service`, for example `"com.example.my-player"`. Use a name of
    /// your own, so that applications do not overwrite each other's token.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// The stored token, or `None` when there is none.
    pub fn load(&self) -> Result<Option<AccessToken>, TokenStoreError> {
        match self.entry()?.get_password() {
            Ok(value) => Ok(Some(AccessToken::new(value))),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(error) => Err(TokenStoreError::Refused(error)),
        }
    }

    /// Store the token, replacing any earlier one.
    pub fn save(&self, token: &AccessToken) -> Result<(), TokenStoreError> {
        self.entry()?
            .set_password(token.expose())
            .map_err(TokenStoreError::Refused)
    }

    /// Remove the token. Removing one that is already absent succeeds.
    pub fn clear(&self) -> Result<(), TokenStoreError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(error) => Err(TokenStoreError::Refused(error)),
        }
    }

    /// Whether the keychain can be used on this machine.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.entry().is_ok()
    }

    fn entry(&self) -> Result<Entry, TokenStoreError> {
        Entry::new(&self.service, ENTRY_NAME).map_err(TokenStoreError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_is_answerable_without_reading_a_secret() {
        let _ = TokenStore::new("ya-music-test").is_available();
    }

    // No test touches a real entry: on macOS that can raise a permission prompt and
    // hang `cargo test`.
}
