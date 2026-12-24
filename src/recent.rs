use serde::Deserialize;

use crate::tracklist::TracklistId;
use crate::wire::{Landing, WireArtist, WireCover, WireOwner, join_artist_names, non_blank};

/// An album or a playlist from the play history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentTracklist {
    /// Identifies the album or playlist.
    pub id: TracklistId,
    /// The title.
    pub title: String,
    /// An album's artists, or a playlist's owner.
    pub subtitle: Option<String>,
    /// The unresolved cover path. Resolve it with [`crate::cover_url`].
    pub cover_uri: Option<String>,
}

/// One entry of a `play_contexts` landing block.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlayContext {
    /// `"album"`, `"playlist"`, or a kind this crate skips.
    context: Option<String>,
    /// `"43481949"` for an album, `"1000000001:3"` for a playlist.
    context_item: Option<String>,
    payload: Option<PlayContextPayload>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct PlayContextPayload {
    title: Option<String>,
    /// An album's cover: a bare templated path.
    cover_uri: Option<String>,
    /// A playlist's cover: an object with the path inside it.
    cover: Option<WireCover>,
    owner: Option<WireOwner>,
    artists: Vec<WireArtist>,
}

impl Landing<PlayContext> {
    /// The history, newest first.
    pub(crate) fn into_recent_tracklists(self) -> Vec<RecentTracklist> {
        self.entities()
            .filter_map(|entity| RecentTracklist::from_wire(entity.data.as_ref()?))
            .collect()
    }
}

impl RecentTracklist {
    /// `None` when the kind, the id or the title cannot be read.
    fn from_wire(played: &PlayContext) -> Option<Self> {
        let payload = played.payload.as_ref()?;
        let id =
            TracklistId::from_context(played.context.as_deref()?, played.context_item.as_deref()?)?;

        Some(Self {
            id,
            title: non_blank(payload.title.as_deref())?,
            subtitle: match id {
                TracklistId::Album(_) => join_artist_names(&payload.artists),
                TracklistId::Playlist(_) => payload.owner.as_ref().and_then(WireOwner::best_name),
            },
            cover_uri: non_blank(payload.cover_uri.as_deref())
                .or_else(|| payload.cover.as_ref()?.first_uri()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracklist::PlaylistId;
    use crate::wire::{Envelope, LandingBlock, LandingEntity};

    fn context(
        context: &str,
        item: &str,
        payload: PlayContextPayload,
    ) -> LandingEntity<PlayContext> {
        LandingEntity {
            id: None,
            data: Some(PlayContext {
                context: Some(context.to_string()),
                context_item: Some(item.to_string()),
                payload: Some(payload),
            }),
        }
    }

    fn album_payload() -> PlayContextPayload {
        PlayContextPayload {
            title: Some("Robotboy".to_string()),
            cover_uri: Some("avatars.yandex.net/get-music-content/a/%%".to_string()),
            artists: vec![WireArtist {
                name: Some("Yung Lean".to_string()),
                ..WireArtist::default()
            }],
            ..PlayContextPayload::default()
        }
    }

    fn playlist_payload() -> PlayContextPayload {
        PlayContextPayload {
            title: Some("Авиарежим: плейлист в самолёт".to_string()),
            cover: Some(WireCover {
                uri: Some("avatars.yandex.net/get-music-user-playlist/b/%%".to_string()),
                ..WireCover::default()
            }),
            owner: Some(WireOwner {
                name: Some("Музыкальная редакция".to_string()),
                ..WireOwner::default()
            }),
            ..PlayContextPayload::default()
        }
    }

    fn feed(entities: Vec<LandingEntity<PlayContext>>) -> Landing<PlayContext> {
        Landing {
            blocks: vec![LandingBlock { entities }],
        }
    }

    #[test]
    fn an_album_is_readable() {
        let recent =
            feed(vec![context("album", "43481949", album_payload())]).into_recent_tracklists();

        assert_eq!(
            recent,
            vec![RecentTracklist {
                id: TracklistId::Album(43_481_949),
                title: "Robotboy".to_string(),
                subtitle: Some("Yung Lean".to_string()),
                cover_uri: Some("avatars.yandex.net/get-music-content/a/%%".to_string()),
            }]
        );
    }

    #[test]
    fn a_playlist_is_readable() {
        let recent = feed(vec![context(
            "playlist",
            "139954184:1632",
            playlist_payload(),
        )])
        .into_recent_tracklists();

        assert_eq!(
            recent,
            vec![RecentTracklist {
                id: TracklistId::Playlist(PlaylistId {
                    owner_uid: 139_954_184,
                    kind: 1632
                }),
                title: "Авиарежим: плейлист в самолёт".to_string(),
                subtitle: Some("Музыкальная редакция".to_string()),
                cover_uri: Some("avatars.yandex.net/get-music-user-playlist/b/%%".to_string()),
            }]
        );
    }

    #[test]
    fn several_artists_join_into_one_line() {
        let payload = PlayContextPayload {
            artists: vec![
                WireArtist {
                    name: Some("телогниет".to_string()),
                    ..WireArtist::default()
                },
                WireArtist {
                    name: Some("  ".to_string()),
                    ..WireArtist::default()
                },
                WireArtist {
                    name: Some("never goodbye".to_string()),
                    ..WireArtist::default()
                },
            ],
            ..album_payload()
        };

        let recent = feed(vec![context("album", "43073287", payload)]).into_recent_tracklists();

        assert_eq!(
            recent[0].subtitle.as_deref(),
            Some("телогниет, never goodbye")
        );
    }

    #[test]
    fn an_unreadable_entry_does_not_lose_the_others() {
        let recent = feed(vec![
            context("artist", "4155092", album_payload()),
            context("album", "not-a-number", album_payload()),
            LandingEntity {
                id: None,
                data: None,
            },
            context("album", "43481949", album_payload()),
        ])
        .into_recent_tracklists();

        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, TracklistId::Album(43_481_949));
    }

    #[test]
    fn an_untitled_context_is_skipped() {
        let payload = PlayContextPayload {
            title: Some("   ".to_string()),
            ..album_payload()
        };

        assert!(
            feed(vec![context("album", "1", payload)])
                .into_recent_tracklists()
                .is_empty()
        );
    }

    #[test]
    fn a_blank_cover_is_no_cover() {
        let payload = PlayContextPayload {
            cover_uri: Some("  ".to_string()),
            cover: Some(WireCover {
                uri: Some(String::new()),
                ..WireCover::default()
            }),
            ..album_payload()
        };

        let recent = feed(vec![context("album", "1", payload)]).into_recent_tracklists();

        assert_eq!(recent[0].cover_uri, None);
    }

    #[test]
    fn the_captured_play_history_keeps_its_ids() {
        let body = include_str!("../fixtures/landing3_play_contexts.json");
        let recent = serde_json::from_str::<Envelope<Landing<PlayContext>>>(body)
            .expect("the fixture is readable")
            .into_result("the play history")
            .expect("no error in the envelope")
            .into_recent_tracklists();

        assert_eq!(recent.len(), 7);
        assert_eq!(recent[0].id, TracklistId::Album(43_481_949));
        assert_eq!(
            recent[1].id,
            TracklistId::Playlist(PlaylistId {
                owner_uid: 139_954_184,
                kind: 1632,
            })
        );
    }
}
