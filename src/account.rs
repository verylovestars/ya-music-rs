use serde::Deserialize;

/// The signed-in account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The display name, or the full name when there is none. Can be blank.
    pub display_name: Option<String>,
    /// The account's login name, when the service gave one.
    pub login: Option<String>,
    /// Whether the account has a Plus subscription.
    pub has_plus: bool,
    /// Whether the service is available to this account.
    pub service_available: bool,
}

impl Account {
    /// The display name, or the login when it is blank.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        // The service sends `""` for an account that never set a name.
        [self.display_name.as_deref(), self.login.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|candidate| !candidate.is_empty())
    }
}

/// An `account/status` response.
#[derive(Debug, Deserialize)]
pub(crate) struct AccountStatus {
    pub(crate) account: WireAccount,
    #[serde(default)]
    pub(crate) plus: WirePlus,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireAccount {
    pub(crate) uid: Option<u64>,
    login: Option<String>,
    full_name: Option<String>,
    display_name: Option<String>,
    service_available: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WirePlus {
    pub(crate) has_plus: bool,
}

impl Account {
    pub(crate) fn from_wire(status: AccountStatus) -> Self {
        let AccountStatus { account, plus } = status;

        Self {
            display_name: account.display_name.or(account.full_name),
            login: account.login,
            has_plus: plus.has_plus,
            service_available: account.service_available,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(display_name: Option<&str>, login: Option<&str>) -> Account {
        Account {
            display_name: display_name.map(str::to_string),
            login: login.map(str::to_string),
            has_plus: false,
            service_available: true,
        }
    }

    #[test]
    fn the_display_name_wins_over_the_login() {
        assert_eq!(summary(Some("Ada"), Some("ada@ya.ru")).label(), Some("Ada"));
    }

    #[test]
    fn the_login_is_the_fallback() {
        assert_eq!(summary(None, Some("ada@ya.ru")).label(), Some("ada@ya.ru"));
    }

    #[test]
    fn a_blank_label_is_treated_as_absent() {
        assert_eq!(summary(Some("   "), None).label(), None);
        assert_eq!(summary(None, None).label(), None);
        assert_eq!(summary(Some(""), Some("")).label(), None);
    }

    #[test]
    fn a_blank_display_name_falls_through_to_the_login() {
        assert_eq!(
            summary(Some(""), Some("ada@ya.ru")).label(),
            Some("ada@ya.ru")
        );
        assert_eq!(
            summary(Some("   "), Some("ada@ya.ru")).label(),
            Some("ada@ya.ru")
        );
    }

    #[test]
    fn the_label_is_trimmed() {
        assert_eq!(summary(Some("  Ada  "), None).label(), Some("Ada"));
    }
}
