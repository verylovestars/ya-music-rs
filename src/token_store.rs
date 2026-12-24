use keyring::{Entry, Error as KeyringError};

use crate::token::{AccessToken, RefreshToken};

const ACCESS_ENTRY: &str = "oauth-access-token";
const REFRESH_ENTRY: &str = "oauth-refresh-token";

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

/// Keeps the access token, and optionally the refresh token, in the OS keychain.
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

    /// The stored access token, or `None` when there is none.
    pub fn load(&self) -> Result<Option<AccessToken>, TokenStoreError> {
        Ok(self.read(ACCESS_ENTRY)?.map(AccessToken::new))
    }

    /// Store the access token, replacing any earlier one.
    pub fn save(&self, token: &AccessToken) -> Result<(), TokenStoreError> {
        self.write(ACCESS_ENTRY, token.expose())
    }

    /// The stored refresh token, or `None` when there is none.
    pub fn load_refresh(&self) -> Result<Option<RefreshToken>, TokenStoreError> {
        Ok(self.read(REFRESH_ENTRY)?.map(RefreshToken::new))
    }

    /// Store the refresh token, replacing any earlier one.
    pub fn save_refresh(&self, token: &RefreshToken) -> Result<(), TokenStoreError> {
        self.write(REFRESH_ENTRY, token.expose())
    }

    /// Remove both tokens. Removing what is already absent succeeds.
    pub fn clear(&self) -> Result<(), TokenStoreError> {
        // Try both, so that one failure does not leave the other token behind.
        let access = self.remove(ACCESS_ENTRY);
        let refresh = self.remove(REFRESH_ENTRY);

        access.and(refresh)
    }

    /// Whether the keychain can be used on this machine.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.entry(ACCESS_ENTRY).is_ok()
    }

    fn read(&self, name: &str) -> Result<Option<String>, TokenStoreError> {
        match self.entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(error) => Err(TokenStoreError::Refused(error)),
        }
    }

    fn write(&self, name: &str, value: &str) -> Result<(), TokenStoreError> {
        self.entry(name)?
            .set_password(value)
            .map_err(TokenStoreError::Refused)
    }

    fn remove(&self, name: &str) -> Result<(), TokenStoreError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(error) => Err(TokenStoreError::Refused(error)),
        }
    }

    fn entry(&self, name: &str) -> Result<Entry, TokenStoreError> {
        Entry::new(&self.service, name).map_err(TokenStoreError::Unavailable)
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
