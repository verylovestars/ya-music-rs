use std::time::Duration;

use crate::account::AccountStatus;
use crate::endpoints::{Endpoints, fetch};
use crate::error::Error;
use crate::stream::{
    DownloadInfo, StreamQuality, StreamSource, fetch_download_info, resolve_stream,
};
use crate::track::{Track, WireTrack};

/// What is needed to play a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playback {
    /// The track's metadata.
    pub track: Track,
    /// What this session may play of the track.
    pub access: PlaybackAccess,
    /// `None` when the track is unavailable, or when no stream could be resolved.
    /// [`crate::Client::stream_source`] tells why.
    pub stream: Option<StreamSource>,
}

/// How much of a track the session may play.
///
/// The service answers 200 for a restricted track and marks the restriction in the
/// response, so a successful request does not mean full playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackAccess {
    /// The full track may be played.
    Full,
    /// Only a preview may be played.
    Preview {
        /// The preview's length.
        duration: Duration,
    },
    /// The track cannot be played.
    Unavailable,
}

impl PlaybackAccess {
    /// Whether the full track may be played.
    #[must_use]
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// The preview length, or `None` when this is not a preview.
    #[must_use]
    pub const fn preview_duration(self) -> Option<Duration> {
        match self {
            Self::Preview { duration } => Some(duration),
            Self::Full | Self::Unavailable => None,
        }
    }

    /// Derive the access from the metadata. `account` is `None` when anonymous.
    fn from_metadata(track: &WireTrack, account: Option<&AccountStatus>) -> Self {
        if track.available == Some(false) {
            return Self::Unavailable;
        }

        let has_plus = account.is_some_and(|status| status.plus.has_plus);
        if has_plus || track.available_full_without_permission == Some(true) {
            return Self::Full;
        }

        match track.preview_duration() {
            Some(duration) => Self::Preview { duration },
            None if track.available_for_premium_users == Some(true) => Self::Unavailable,
            None => Self::Full,
        }
    }

    /// Combine this access with what the stream endpoint returned, which can be a
    /// preview even when the metadata named no restriction.
    fn narrowed_by_stream(self, stream: StreamExtent, duration: Option<Duration>) -> Self {
        if self == Self::Unavailable || stream == StreamExtent::Full {
            return self;
        }

        duration
            .or_else(|| self.preview_duration())
            .map_or(Self::Unavailable, |duration| Self::Preview { duration })
    }
}

/// How much of a track the stream endpoint offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamExtent {
    Full,
    Preview,
}

/// A track, what the session may do with it, and the `download-info` list, kept so
/// that it is not requested again.
pub(crate) struct TrackAccess {
    track: Track,
    pub(crate) access: PlaybackAccess,
    download_info: Option<Vec<DownloadInfo>>,
}

pub(crate) async fn resolve_access(
    endpoints: &Endpoints,
    track_id: &str,
) -> Result<TrackAccess, Error> {
    // Best effort: an unreadable tier is treated as no subscription.
    let account = fetch::<AccountStatus>(endpoints.account_status(), "the account status")
        .await
        .ok();
    let tracks: Vec<WireTrack> = fetch(endpoints.track(track_id), "the track").await?;

    let (wire, track) = tracks
        .first()
        .and_then(|wire| Some((wire, wire.to_track()?)))
        .ok_or_else(|| Error::NotFound(format!("track {track_id}")))?;
    let access = PlaybackAccess::from_metadata(wire, account.as_ref());

    // A failure here is not permission to play, so the metadata verdict stands.
    let download_info = fetch_download_info(endpoints, track_id).await.ok();
    let is_preview = download_info
        .as_ref()
        .is_some_and(|streams| !streams.is_empty() && streams.iter().all(|stream| stream.preview));
    let extent = if is_preview {
        StreamExtent::Preview
    } else {
        StreamExtent::Full
    };

    Ok(TrackAccess {
        track,
        access: access.narrowed_by_stream(extent, wire.preview_duration()),
        download_info,
    })
}

pub(crate) async fn resolve_playback(
    endpoints: &Endpoints,
    track_id: &str,
    quality: StreamQuality,
) -> Result<Playback, Error> {
    let TrackAccess {
        track,
        access,
        download_info,
    } = resolve_access(endpoints, track_id).await?;

    let stream = if access == PlaybackAccess::Unavailable {
        None
    } else {
        // A failed stream still leaves the track and the access usable.
        resolve_stream(endpoints, track_id, quality, download_info)
            .await
            .ok()
    };

    Ok(Playback {
        track,
        access,
        stream,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const THIRTY_SECONDS: Duration = Duration::from_secs(30);

    #[test]
    fn an_unavailable_track_stays_unavailable_whatever_the_stream_says() {
        let access = PlaybackAccess::Unavailable;

        assert_eq!(
            access.narrowed_by_stream(StreamExtent::Full, Some(THIRTY_SECONDS)),
            PlaybackAccess::Unavailable
        );
    }

    #[test]
    fn a_preview_stream_downgrades_a_full_access() {
        let access = PlaybackAccess::Full;

        assert_eq!(
            access.narrowed_by_stream(StreamExtent::Preview, Some(THIRTY_SECONDS)),
            PlaybackAccess::Preview {
                duration: THIRTY_SECONDS
            }
        );
    }

    #[test]
    fn a_preview_with_no_stated_duration_is_not_guessed() {
        assert_eq!(
            PlaybackAccess::Full.narrowed_by_stream(StreamExtent::Preview, None),
            PlaybackAccess::Unavailable
        );
    }

    #[test]
    fn a_preview_keeps_its_metadata_duration_when_the_stream_states_none() {
        let access = PlaybackAccess::Preview {
            duration: THIRTY_SECONDS,
        };

        assert_eq!(
            access.narrowed_by_stream(StreamExtent::Preview, None),
            PlaybackAccess::Preview {
                duration: THIRTY_SECONDS
            }
        );
    }

    #[test]
    fn a_full_stream_leaves_a_full_access_alone() {
        assert_eq!(
            PlaybackAccess::Full.narrowed_by_stream(StreamExtent::Full, None),
            PlaybackAccess::Full
        );
        assert!(PlaybackAccess::Full.is_full());
    }

    #[test]
    fn only_a_preview_reports_a_duration() {
        assert_eq!(PlaybackAccess::Full.preview_duration(), None);
        assert_eq!(PlaybackAccess::Unavailable.preview_duration(), None);
        assert_eq!(
            PlaybackAccess::Preview {
                duration: THIRTY_SECONDS
            }
            .preview_duration(),
            Some(THIRTY_SECONDS)
        );
    }
}
