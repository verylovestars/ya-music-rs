//! The shapes that several of the service's responses share.
//!
//! Nearly every field is optional, so that one odd entry does not fail the whole
//! response.

use serde::{Deserialize, Deserializer};

use crate::error::Error;
use crate::library::ArtistRef;

/// The `{ result, error }` envelope around every response.
///
/// The service reports an unusable token here rather than with an HTTP status.
#[derive(Debug, Deserialize)]
pub(crate) struct Envelope<T> {
    result: Option<T>,
    error: Option<ServiceError>,
}

/// The error half of an [`Envelope`].
#[derive(Debug, Deserialize)]
struct ServiceError {
    name: String,
}

impl<T> Envelope<T> {
    /// The result, or the error the service reported. `subject` names the request in
    /// the error message.
    pub(crate) fn into_result(self, subject: &str) -> Result<T, Error> {
        if let Some(error) = self.error {
            return Err(Error::from_service_name(&error.name));
        }

        self.result
            .ok_or_else(|| Error::MalformedResponse(format!("{subject} answered with no result")))
    }

    /// Success, or the error the service reported. For requests that may succeed
    /// with no result.
    pub(crate) fn into_acknowledgement(self) -> Result<(), Error> {
        match self.error {
            Some(error) => Err(Error::from_service_name(&error.name)),
            None => Ok(()),
        }
    }
}

/// A `landing3` response, whose entities carry a `T`.
#[derive(Debug, Deserialize)]
pub(crate) struct Landing<T> {
    #[serde(default = "Vec::new")]
    pub(crate) blocks: Vec<LandingBlock<T>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LandingBlock<T> {
    #[serde(default = "Vec::new")]
    pub(crate) entities: Vec<LandingEntity<T>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LandingEntity<T> {
    #[serde(default, deserialize_with = "id_as_string")]
    pub(crate) id: Option<String>,
    pub(crate) data: Option<T>,
}

impl<T> Landing<T> {
    /// The entities of every block, in order.
    pub(crate) fn entities(&self) -> impl Iterator<Item = &LandingEntity<T>> {
        self.blocks.iter().flat_map(|block| &block.entities)
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct WireArtist {
    #[serde(default, deserialize_with = "id_as_number")]
    pub(crate) id: Option<u64>,
    pub(crate) name: Option<String>,
}

/// The artists' names joined with commas, or `None` when none is readable.
pub(crate) fn join_artist_names(artists: &[WireArtist]) -> Option<String> {
    let names: Vec<String> = artists
        .iter()
        .filter_map(|artist| non_blank(artist.name.as_deref()))
        .collect();

    (!names.is_empty()).then(|| names.join(", "))
}

/// Each artist with a readable name, in order.
pub(crate) fn artist_refs(artists: &[WireArtist]) -> Vec<ArtistRef> {
    artists
        .iter()
        .filter_map(|artist| {
            Some(ArtistRef {
                // The service writes 0 for an artist that has no page.
                id: artist.id.filter(|id| *id > 0),
                name: non_blank(artist.name.as_deref())?,
            })
        })
        .collect()
}

/// A playlist's owner.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireOwner {
    pub(crate) name: Option<String>,
    pub(crate) display_name: Option<String>,
    pub(crate) full_name: Option<String>,
    pub(crate) login: Option<String>,
}

impl WireOwner {
    /// The first name that is not blank, with the login as the last resort.
    pub(crate) fn best_name(&self) -> Option<String> {
        [&self.name, &self.display_name, &self.full_name, &self.login]
            .into_iter()
            .find_map(|name| non_blank(name.as_deref()))
    }
}

/// A cover sent as an object. A `pic` cover has a `uri`, and a `mosaic` cover has
/// four paths in `items_uri`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireCover {
    pub(crate) uri: Option<String>,
    pub(crate) items_uri: Vec<String>,
}

impl WireCover {
    /// The first path that is not blank.
    pub(crate) fn first_uri(&self) -> Option<String> {
        self.uri
            .iter()
            .chain(&self.items_uri)
            .find_map(|uri| non_blank(Some(uri)))
    }
}

/// The trimmed value, or `None` when it is blank. The service writes "absent" as a
/// missing key, as `null` and as `""`.
pub(crate) fn non_blank(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// An id, which the service sends as a string or as a number, depending on the
/// endpoint.
#[derive(Deserialize)]
#[serde(untagged)]
enum WireId {
    Number(u64),
    Text(String),
}

/// Accept `364729` or `"364729"`. Text that is not a number is `None`.
pub(crate) fn id_as_number<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let id = Option::<WireId>::deserialize(deserializer)?;

    Ok(id.and_then(|id| match id {
        WireId::Number(number) => Some(number),
        WireId::Text(text) => text.trim().parse().ok(),
    }))
}

/// Accept `"364729"` or `364729`.
pub(crate) fn id_as_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let id = Option::<WireId>::deserialize(deserializer)?;

    Ok(id.map(|id| match id {
        WireId::Number(number) => number.to_string(),
        WireId::Text(text) => text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Payload;

    #[test]
    fn a_reported_error_wins_over_a_result() {
        let envelope: Envelope<Payload> = Envelope {
            result: Some(Payload),
            error: Some(ServiceError {
                name: "session-expired".to_string(),
            }),
        };

        assert!(matches!(
            envelope.into_result("the feed"),
            Err(Error::SessionExpired)
        ));
    }

    #[test]
    fn an_envelope_with_nothing_in_it_is_a_service_error() {
        let envelope: Envelope<Payload> = Envelope {
            result: None,
            error: None,
        };

        let error = envelope.into_result("the landing feed").unwrap_err();
        assert!(
            matches!(&error, Error::MalformedResponse(message) if message.contains("landing feed"))
        );
    }

    #[test]
    fn an_acknowledgement_needs_no_result_but_reports_an_error() {
        let read = |body| {
            serde_json::from_str::<Envelope<serde::de::IgnoredAny>>(body)
                .expect("readable")
                .into_acknowledgement()
        };

        assert!(read(r#"{"invocationInfo":{}}"#).is_ok());
        assert!(read(r#"{"result":null}"#).is_ok());
        assert!(read(r#"{"result":"ok"}"#).is_ok());
        assert!(matches!(
            read(r#"{"error":{"name":"session-expired"}}"#),
            Err(Error::SessionExpired)
        ));
    }

    #[test]
    fn blankness_is_absence_however_the_service_spells_it() {
        assert_eq!(non_blank(None), None);
        assert_eq!(non_blank(Some("")), None);
        assert_eq!(non_blank(Some("  \n ")), None);
        assert_eq!(non_blank(Some("  Дежавю ")).as_deref(), Some("Дежавю"));
    }

    #[test]
    fn a_named_uri_is_chosen() {
        let cover = WireCover {
            uri: Some("avatars.yandex.net/a/%%".to_string()),
            items_uri: vec!["avatars.yandex.net/b/%%".to_string()],
        };

        assert_eq!(
            cover.first_uri().as_deref(),
            Some("avatars.yandex.net/a/%%")
        );
    }

    #[test]
    fn a_mosaic_falls_back_to_its_first_item() {
        let cover = WireCover {
            uri: None,
            items_uri: vec![
                "avatars.yandex.net/one/%%".to_string(),
                "avatars.yandex.net/two/%%".to_string(),
            ],
        };

        assert_eq!(
            cover.first_uri().as_deref(),
            Some("avatars.yandex.net/one/%%")
        );
    }

    #[test]
    fn a_blank_uri_does_not_shadow_the_items() {
        let cover = WireCover {
            uri: Some(String::new()),
            items_uri: vec!["avatars.yandex.net/one/%%".to_string()],
        };

        assert_eq!(
            cover.first_uri().as_deref(),
            Some("avatars.yandex.net/one/%%"),
            "a blank uri swallowed the mosaic fallback"
        );
    }

    #[test]
    fn a_whitespace_uri_does_not_shadow_the_items() {
        let cover = WireCover {
            uri: Some("  \n".to_string()),
            items_uri: vec!["  ".to_string(), "avatars.yandex.net/two/%%".to_string()],
        };

        assert_eq!(
            cover.first_uri().as_deref(),
            Some("avatars.yandex.net/two/%%")
        );
    }

    #[test]
    fn a_cover_with_nothing_in_it_resolves_to_nothing() {
        let cover = WireCover {
            uri: Some("   ".to_string()),
            items_uri: vec![String::new()],
        };

        assert_eq!(cover.first_uri(), None);
    }

    #[test]
    fn an_absent_cover_resolves_to_nothing() {
        assert_eq!(WireCover::default().first_uri(), None);
    }
}
