use serde::Deserialize;

use crate::tracklist::PlaylistId;
use crate::wire::{Landing, LandingEntity, WireCover, non_blank};

/// A playlist the service generates for the account, such as the playlist of the day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalPlaylist {
    /// The landing feed's own id for this entry. Not a playlist id.
    pub entity_id: String,
    /// Identifies the playlist, when the service did.
    pub id: Option<PlaylistId>,
    /// The title.
    pub title: String,
    /// The description, when there is one.
    pub description: Option<String>,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
}

/// The wrapper around each playlist. `data` is absent while the service is still
/// generating the playlist.
#[derive(Debug, Deserialize)]
pub(crate) struct GeneratedPlaylist {
    data: Option<GeneratedPlaylistData>,
}

#[derive(Debug, Deserialize)]
struct GeneratedPlaylistData {
    title: Option<String>,
    description: Option<String>,
    cover: Option<WireCover>,
    /// The owner's account id.
    uid: Option<u64>,
    /// The playlist's number within that owner's account.
    kind: Option<u64>,
}

impl Landing<GeneratedPlaylist> {
    pub(crate) fn into_personal_playlists(self) -> Vec<PersonalPlaylist> {
        self.entities()
            .filter_map(PersonalPlaylist::from_wire)
            .collect()
    }
}

impl PersonalPlaylist {
    /// `None` when the entity id or the title is missing.
    fn from_wire(entity: &LandingEntity<GeneratedPlaylist>) -> Option<Self> {
        let playlist = entity.data.as_ref()?.data.as_ref()?;

        Some(Self {
            entity_id: non_blank(entity.id.as_deref())?,
            id: playlist
                .uid
                .zip(playlist.kind)
                .map(|(owner_uid, kind)| PlaylistId { owner_uid, kind }),
            title: non_blank(playlist.title.as_deref())?,
            description: non_blank(playlist.description.as_deref()),
            cover_uri: playlist.cover.as_ref().and_then(WireCover::first_uri),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Envelope, LandingBlock};

    fn playlist(
        title: &str,
        description: Option<&str>,
        cover: Option<WireCover>,
    ) -> LandingEntity<GeneratedPlaylist> {
        identified(
            title,
            description,
            cover,
            Some(692_529_388),
            Some(186_618_111),
        )
    }

    fn identified(
        title: &str,
        description: Option<&str>,
        cover: Option<WireCover>,
        uid: Option<u64>,
        kind: Option<u64>,
    ) -> LandingEntity<GeneratedPlaylist> {
        LandingEntity {
            id: Some("kDIOy9a8".to_string()),
            data: Some(GeneratedPlaylist {
                data: Some(GeneratedPlaylistData {
                    title: Some(title.to_string()),
                    description: description.map(str::to_owned),
                    cover,
                    uid,
                    kind,
                }),
            }),
        }
    }

    fn feed(entities: Vec<LandingEntity<GeneratedPlaylist>>) -> Landing<GeneratedPlaylist> {
        Landing {
            blocks: vec![LandingBlock { entities }],
        }
    }

    #[test]
    fn an_entity_is_readable() {
        let entries = feed(vec![playlist(
            "Премьера",
            Some("Только новинки"),
            Some(WireCover {
                uri: Some("avatars.yandex.net/a/%%".to_string()),
                items_uri: Vec::new(),
            }),
        )])
        .into_personal_playlists();

        assert_eq!(
            entries,
            vec![PersonalPlaylist {
                entity_id: "kDIOy9a8".to_string(),
                title: "Премьера".to_string(),
                description: Some("Только новинки".to_string()),
                cover_uri: Some("avatars.yandex.net/a/%%".to_string()),
                id: Some(PlaylistId {
                    owner_uid: 692_529_388,
                    kind: 186_618_111
                }),
            }]
        );
    }

    #[test]
    fn the_identity_is_the_pair_and_not_the_landing_id() {
        let entries = feed(vec![playlist("Премьера", None, None)]).into_personal_playlists();

        assert_eq!(entries[0].entity_id, "kDIOy9a8");
        assert_eq!(
            entries[0].id,
            Some(PlaylistId {
                owner_uid: 692_529_388,
                kind: 186_618_111
            })
        );
    }

    #[test]
    fn half_an_identity_resolves_to_none() {
        for (uid, kind) in [
            (Some(692_529_388), None),
            (None, Some(186_618_111)),
            (None, None),
        ] {
            let entries =
                feed(vec![identified("Премьера", None, None, uid, kind)]).into_personal_playlists();

            assert_eq!(entries.len(), 1, "an unidentified entity was dropped");
            assert_eq!(entries[0].id, None);
            assert_eq!(entries[0].title, "Премьера");
        }
    }

    #[test]
    fn an_entity_with_no_playlist_is_skipped() {
        let entries = feed(vec![
            LandingEntity {
                id: Some("not-ready".to_string()),
                data: Some(GeneratedPlaylist { data: None }),
            },
            playlist("Дежавю", None, None),
        ])
        .into_personal_playlists();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "Дежавю");
    }

    #[test]
    fn a_blank_description_is_no_subtitle() {
        let entries = feed(vec![playlist("Премьера", Some("   "), None)]).into_personal_playlists();

        assert_eq!(entries[0].description, None);
    }

    #[test]
    fn an_untitled_entity_is_skipped() {
        let entries = feed(vec![playlist("  ", None, None)]).into_personal_playlists();

        assert!(entries.is_empty());
    }

    #[test]
    fn the_captured_landing_feed_yields_playlists_with_covers() {
        let body = include_str!("../fixtures/landing3_personal_playlists.json");
        let playlists = serde_json::from_str::<Envelope<Landing<GeneratedPlaylist>>>(body)
            .expect("the fixture is readable")
            .into_result("the landing feed")
            .expect("no error in the envelope")
            .into_personal_playlists();

        assert_eq!(playlists.len(), 2);
        assert!(
            playlists
                .iter()
                .all(|playlist| playlist.cover_uri.is_some())
        );
    }
}
