use std::sync::OnceLock;

use crate::endpoints::{build_http_client, client_headers};
use crate::error::Error;
use crate::runtime::run_on_runtime;

/// What the service puts in a cover path where the size belongs.
const SIZE_TEMPLATE: &str = "%%";

const SCHEME: &str = "https://";

/// The cover sizes this crate can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverSize {
    /// 100×100 pixels.
    Small,
    /// 200×200 pixels.
    Medium,
    /// 400×400 pixels.
    Large,
}

impl CoverSize {
    /// The size as the service writes it.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Small => "100x100",
            Self::Medium => "200x200",
            Self::Large => "400x400",
        }
    }
}

/// Turn a cover path from the service into a URL.
///
/// Fills in the size and adds the scheme when it is missing. `None` when the path is
/// blank.
#[must_use]
pub fn cover_url(cover_uri: &str, size: CoverSize) -> Option<String> {
    let path = cover_uri.trim();
    if path.is_empty() {
        return None;
    }

    // A path can name the size more than once.
    let resolved = path.replace(SIZE_TEMPLATE, size.as_str());

    Some(if has_scheme(&resolved) {
        resolved
    } else {
        format!("{SCHEME}{resolved}")
    })
}

/// Whether the value starts with a scheme. A colon in a later path segment does not
/// count.
fn has_scheme(value: &str) -> bool {
    value
        .split_once("://")
        .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains('/'))
}

/// Shared by every cover request, so that connections are reused. Carries no token.
///
/// `OnceLock` rather than `LazyLock`, because building the client can fail.
static COVER_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn cover_client() -> Result<&'static reqwest::Client, Error> {
    if let Some(client) = COVER_CLIENT.get() {
        return Ok(client);
    }

    let client = build_http_client(client_headers())?;

    Ok(COVER_CLIENT.get_or_init(|| client))
}

/// Fetch a cover. Returns the encoded image as the host sent it.
///
/// Build the URL with [`cover_url`].
pub async fn fetch_cover(url: &str) -> Result<Vec<u8>, Error> {
    let request = cover_client()?.get(url);

    run_on_runtime(async move {
        // Checked first, because a missing cover comes with an HTML error page.
        let response = request.send().await?.error_for_status()?;

        Ok(response.bytes().await?.into())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATED: &str = "avatars.yandex.net/get-music-content/1/2/3/%%";

    #[test]
    fn a_templated_path_gains_a_scheme_and_a_size() {
        assert_eq!(
            cover_url(TEMPLATED, CoverSize::Small).as_deref(),
            Some("https://avatars.yandex.net/get-music-content/1/2/3/100x100")
        );
    }

    #[test]
    fn every_size_substitutes_its_own_dimensions() {
        for (size, expected) in [
            (CoverSize::Small, "100x100"),
            (CoverSize::Medium, "200x200"),
            (CoverSize::Large, "400x400"),
        ] {
            let url = cover_url(TEMPLATED, size).expect("a templated path resolves");

            assert!(
                url.ends_with(expected),
                "{size:?} resolved to {url}, which does not end with {expected}"
            );
            assert!(
                !url.contains(SIZE_TEMPLATE),
                "{size:?} left the template unsubstituted in {url}"
            );
        }
    }

    #[test]
    fn a_path_with_no_template_is_left_alone() {
        assert_eq!(
            cover_url(
                "avatars.yandex.net/get-music-content/1/2/3/200x200",
                CoverSize::Large
            )
            .as_deref(),
            Some("https://avatars.yandex.net/get-music-content/1/2/3/200x200")
        );
    }

    #[test]
    fn every_occurrence_of_the_template_is_substituted() {
        let url = cover_url("host/%%/thumb/%%", CoverSize::Small).expect("resolves");

        assert_eq!(url, "https://host/100x100/thumb/100x100");
    }

    #[test]
    fn an_empty_path_resolves_to_nothing() {
        assert_eq!(cover_url("", CoverSize::Small), None);
    }

    #[test]
    fn a_whitespace_only_path_resolves_to_nothing() {
        assert_eq!(cover_url("   \t\n ", CoverSize::Large), None);
    }

    #[test]
    fn an_https_value_keeps_its_own_scheme() {
        assert_eq!(
            cover_url(
                "https://avatars.yandex.net/get-music-content/1/2/3/%%",
                CoverSize::Medium
            )
            .as_deref(),
            Some("https://avatars.yandex.net/get-music-content/1/2/3/200x200")
        );
    }

    #[test]
    fn an_http_value_keeps_its_own_scheme() {
        assert_eq!(
            cover_url(
                "http://avatars.yandex.net/get-music-content/1/2/3/%%",
                CoverSize::Small
            )
            .as_deref(),
            Some("http://avatars.yandex.net/get-music-content/1/2/3/100x100")
        );
    }

    #[test]
    fn surrounding_whitespace_is_trimmed_before_resolution() {
        assert_eq!(
            cover_url("  host/%%\n", CoverSize::Small).as_deref(),
            Some("https://host/100x100")
        );
    }

    #[test]
    fn a_colon_in_a_path_segment_does_not_read_as_a_scheme() {
        assert_eq!(
            cover_url("host/get-music-content/a:b/%%", CoverSize::Small).as_deref(),
            Some("https://host/get-music-content/a:b/100x100")
        );
    }

    #[test]
    fn the_cover_client_is_created_once_and_reused() {
        let first = cover_client().expect("built");
        let second = cover_client().expect("reused");

        assert!(std::ptr::eq(first, second));
    }

    /// Fetches a real cover at every size and prints the result.
    ///
    /// `cargo test probe_what_the_cover_host_serves -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs the network"]
    async fn probe_what_the_cover_host_serves() {
        let client =
            crate::client::Client::anonymous().expect("a client with no token always builds");

        let Ok(page) = client
            .search("Кино", crate::search::SearchScope::All, 0)
            .await
        else {
            println!("skipped: the search did not answer");
            return;
        };
        let Some(cover_uri) = page.tracks.iter().find_map(|track| track.cover_uri.clone()) else {
            println!("skipped: no track in the answer named a cover");
            return;
        };

        println!("template: {cover_uri}");

        for size in [CoverSize::Small, CoverSize::Medium, CoverSize::Large] {
            let url = cover_url(&cover_uri, size).expect("a service path resolves");

            match fetch_cover(&url).await {
                Ok(bytes) => println!(
                    "{size:?} {url} -> {} bytes, leading {:02X?}",
                    bytes.len(),
                    &bytes[..bytes.len().min(4)]
                ),
                Err(error) => println!("{size:?} {url} -> {error}"),
            }
        }

        let missing = cover_url(
            "avatars.yandex.net/get-music-content/0/0/0/%%",
            CoverSize::Small,
        )
        .expect("resolves");
        println!("missing -> {:?}", fetch_cover(&missing).await.err());
    }
}
