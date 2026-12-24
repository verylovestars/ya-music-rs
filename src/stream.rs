use serde::Deserialize;

use crate::cipher::StreamKey;
use crate::endpoints::{Endpoints, fetch};
use crate::error::Error;

/// A playable stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSource {
    /// A direct, signed URL. It expires soon, so do not cache it.
    pub url: String,
    /// The codec, as the service names it: `"mp3"`, `"aac"` or `"aac-mp4"`.
    pub codec: String,
    /// The bitrate in kilobits per second. The service can state 0 for FLAC, which
    /// means unknown.
    pub bitrate_kbps: u32,
    /// The stream's length in bytes, when the service stated one.
    pub byte_len: Option<u64>,
    /// Whether the service marked this stream as a preview. `None` when it did not
    /// say. [`crate::PlaybackAccess`] is the authoritative answer.
    pub is_preview: Option<bool>,
    /// The key to decrypt the file with. `None` when the file is not encrypted.
    ///
    /// Only [`StreamQuality::Lossless`] yields encrypted files. Pass what you download
    /// through [`StreamKey::decryptor`] before decoding it.
    pub key: Option<StreamKey>,
}

impl StreamSource {
    /// The file extension to pass to a decoder such as Symphonia as a hint. `None` for
    /// an unknown codec.
    #[must_use]
    pub fn file_extension(&self) -> Option<&'static str> {
        file_extension(&self.codec)
    }
}

/// FLAC is asked for only by [`StreamQuality::Lossless`]. `he-aac` is never asked
/// for.
fn file_extension(codec: &str) -> Option<&'static str> {
    match codec {
        "mp3" => Some("mp3"),
        "aac-mp4" => Some("m4a"),
        "aac" => Some("aac"),
        "flac" => Some("flac"),
        "flac-mp4" => Some("mp4"),
        _ => None,
    }
}

/// Whether this crate may pick a stream in this codec.
fn is_decodable(codec: &str) -> bool {
    file_extension(codec).is_some()
}

/// How a file is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transport {
    /// As it is.
    Raw,
    /// Encrypted, with the key in the answer.
    Encrypted,
}

impl Transport {
    /// The service's name for the transport.
    pub(crate) const fn param(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Encrypted => "encraw",
        }
    }
}

/// Which quality to ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StreamQuality {
    /// About 192 kbps. Available without a Plus subscription.
    #[default]
    Standard,
    /// The highest lossy bitrate. Needs a Plus subscription.
    High,
    /// FLAC when the track has it, else the highest lossy bitrate. Needs a Plus
    /// subscription. The decoder must read FLAC, plain or in MP4.
    ///
    /// The file is usually encrypted: see [`StreamSource::key`].
    Lossless,
}

impl StreamQuality {
    /// The service's name for the quality.
    ///
    /// Measured with `probe_what_the_service_offers`:
    ///
    /// | asked | offered |
    /// | --- | --- |
    /// | `lq` | `aac` 192 kbps |
    /// | `nq` | `aac-mp4` 192 kbps |
    /// | `lossless` | `aac-mp4` 256 kbps |
    ///
    /// `lq` has the same bitrate as `nq`, but bare `aac` has no seek table.
    /// `lossless` does not answer with FLAC, because [`crate::endpoints::CODECS`]
    /// leaves it out.
    pub(crate) const fn tier(self) -> &'static str {
        match self {
            Self::Standard => "nq",
            Self::High | Self::Lossless => "lossless",
        }
    }

    /// The codecs to ask the service for.
    pub(crate) const fn codecs(self) -> &'static [&'static str] {
        match self {
            Self::Standard | Self::High => crate::endpoints::CODECS,
            Self::Lossless => crate::endpoints::LOSSLESS_CODECS,
        }
    }

    /// The transports to try, in order. The service can refuse a lossless file that is
    /// not encrypted. Lossy files come unencrypted, which is less work for the caller.
    const fn transports(self) -> &'static [Transport] {
        match self {
            Self::Standard | Self::High => &[Transport::Raw],
            Self::Lossless => &[Transport::Encrypted, Transport::Raw],
        }
    }

    /// Pick a decodable stream by bitrate: the highest for `High`, the lowest for
    /// `Standard`.
    fn choose(self, streams: &[DownloadInfo]) -> Option<&DownloadInfo> {
        let allows_flac = matches!(self, Self::Lossless);
        let decodable = streams.iter().filter(|stream| {
            is_decodable(&stream.codec) && (allows_flac || !stream.codec.starts_with("flac"))
        });

        match self {
            Self::High | Self::Lossless => decodable.max_by_key(|stream| stream.bitrate_in_kbps),
            Self::Standard => decodable.min_by_key(|stream| stream.bitrate_in_kbps),
        }
    }
}

/// One entry of a `download-info` response.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadInfo {
    pub(crate) codec: String,
    pub(crate) bitrate_in_kbps: u32,
    #[serde(default)]
    pub(crate) preview: bool,
    /// Where the XML that the direct link is built from is.
    #[serde(rename = "downloadInfoUrl")]
    link_info_url: String,
}

/// A `get-file-info` response.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileInfoResult {
    pub(crate) download_info: FileInfo,
}

#[derive(Deserialize)]
pub(crate) struct FileInfo {
    #[serde(default)]
    url: String,
    /// The same file on several hosts.
    #[serde(default)]
    urls: Vec<String>,
    pub(crate) codec: String,
    pub(crate) bitrate: u32,
    pub(crate) size: Option<u64>,
    /// Can differ from the one asked for.
    transport: Option<String>,
    key: Option<String>,
}

/// Leaves out the key and the signed URLs.
impl std::fmt::Debug for FileInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileInfo")
            .field("codec", &self.codec)
            .field("bitrate", &self.bitrate)
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

impl FileInfo {
    /// `None` when there is no URL, or when the file is encrypted and the key is
    /// missing or unreadable, so that noise is never passed off as audio.
    fn into_source(self, asked: Transport) -> Option<StreamSource> {
        let transport = self.transport.as_deref().unwrap_or(asked.param());
        let key = if transport == Transport::Raw.param() {
            None
        } else {
            Some(StreamKey::from_hex(self.key.as_deref()?)?)
        };

        Some(StreamSource {
            url: std::iter::once(self.url)
                .chain(self.urls)
                .find(|url| !url.is_empty())?,
            codec: self.codec,
            bitrate_kbps: self.bitrate,
            byte_len: self.size,
            // This endpoint does not say.
            is_preview: None,
            key,
        })
    }
}

pub(crate) async fn fetch_download_info(
    endpoints: &Endpoints,
    track_id: &str,
) -> Result<Vec<DownloadInfo>, Error> {
    fetch(endpoints.download_info(track_id), "the download info").await
}

/// Resolve a stream URL.
///
/// Tries file-info first: one request, with control over quality and codec. Falls
/// back to download-info, which is MP3 only but answers in more cases.
/// `download_info` is that list, when the caller already has it.
pub(crate) async fn resolve_stream(
    endpoints: &Endpoints,
    track_id: &str,
    quality: StreamQuality,
    download_info: Option<Vec<DownloadInfo>>,
) -> Result<StreamSource, Error> {
    for transport in quality.transports() {
        let request = endpoints.file_info(track_id, quality.tier(), quality.codecs(), *transport);

        if let Ok(FileInfoResult { download_info }) = fetch(request, "the file info").await
            && let Some(source) = download_info.into_source(*transport)
        {
            return Ok(source);
        }
    }

    let streams = match download_info {
        Some(streams) => streams,
        None => fetch_download_info(endpoints, track_id).await?,
    };

    let chosen = quality
        .choose(&streams)
        .ok_or_else(|| Error::NotFound(format!("a playable stream for track {track_id}")))?;

    Ok(StreamSource {
        url: endpoints.direct_link(&chosen.link_info_url).await?,
        codec: chosen.codec.clone(),
        bitrate_kbps: chosen.bitrate_in_kbps,
        byte_len: None,
        is_preview: Some(chosen.preview),
        key: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(streams: &[(&str, u32)]) -> Vec<DownloadInfo> {
        streams
            .iter()
            .map(|(codec, bitrate_in_kbps)| DownloadInfo {
                codec: (*codec).to_owned(),
                bitrate_in_kbps: *bitrate_in_kbps,
                preview: false,
                link_info_url: String::new(),
            })
            .collect()
    }

    fn chosen_bitrate(quality: StreamQuality, streams: &[(&str, u32)]) -> Option<u32> {
        quality
            .choose(&offered(streams))
            .map(|stream| stream.bitrate_in_kbps)
    }

    #[test]
    fn high_takes_the_best_bitrate_and_standard_the_cheapest() {
        let streams = [("mp3", 192), ("mp3", 320), ("mp3", 128)];

        assert_eq!(chosen_bitrate(StreamQuality::High, &streams), Some(320));
        assert_eq!(chosen_bitrate(StreamQuality::Standard, &streams), Some(128));
    }

    #[test]
    fn a_stream_that_cannot_be_decoded_is_never_chosen() {
        let streams = [("opus-webm", 900), ("mp3", 192)];

        assert_eq!(chosen_bitrate(StreamQuality::High, &streams), Some(192));
        assert_eq!(chosen_bitrate(StreamQuality::High, &streams[..1]), None);
        assert_eq!(chosen_bitrate(StreamQuality::High, &[]), None);
    }

    #[test]
    fn flac_is_chosen_only_for_lossless() {
        let streams = [("flac", 900), ("mp3", 320)];

        assert_eq!(chosen_bitrate(StreamQuality::Lossless, &streams), Some(900));
        assert_eq!(chosen_bitrate(StreamQuality::High, &streams), Some(320));
    }

    #[test]
    fn the_two_tiers_ask_for_different_things() {
        assert_ne!(StreamQuality::Standard.tier(), StreamQuality::High.tier());
    }

    #[test]
    fn only_codecs_with_a_decoder_hint_are_requested() {
        for quality in [
            StreamQuality::Standard,
            StreamQuality::High,
            StreamQuality::Lossless,
        ] {
            assert!(quality.codecs().iter().copied().all(is_decodable));
        }
    }

    fn source(asked: Transport, body: &str) -> Option<StreamSource> {
        serde_json::from_str::<FileInfoResult>(body)
            .expect("decodes")
            .download_info
            .into_source(asked)
    }

    #[test]
    fn an_encrypted_file_carries_its_key() {
        let stream = source(
            Transport::Encrypted,
            r#"{"downloadInfo":{"codec":"flac-mp4","bitrate":0,"size":9,"transport":"encraw",
                "key":"000102030405060708090a0b0c0d0e0f","urls":["https://x.test/f"]}}"#,
        )
        .expect("a stream");

        assert!(stream.key.is_some());
        assert_eq!(stream.url, "https://x.test/f");
    }

    #[test]
    fn an_encrypted_file_without_a_usable_key_is_refused() {
        for key in ["null", r#""""#, r#""odd""#] {
            let body = format!(
                r#"{{"downloadInfo":{{"codec":"flac","bitrate":0,"url":"https://x.test/f","key":{key}}}}}"#
            );
            assert_eq!(source(Transport::Encrypted, &body), None, "{key}");
        }
    }

    #[test]
    fn a_file_the_service_did_not_encrypt_has_no_key() {
        let body = r#"{"downloadInfo":{"codec":"mp3","bitrate":320,"transport":"raw",
            "url":"https://x.test/f"}}"#;

        let stream = source(Transport::Encrypted, body).expect("a stream");
        assert_eq!(stream.key, None);
    }

    #[test]
    fn only_lossless_can_come_encrypted() {
        let encrypts =
            |quality: StreamQuality| quality.transports().contains(&Transport::Encrypted);

        assert!(encrypts(StreamQuality::Lossless));
        assert!(!encrypts(StreamQuality::High));
        assert!(!encrypts(StreamQuality::Standard));
    }

    #[test]
    fn only_lossless_asks_for_flac() {
        let asks_flac = |quality: StreamQuality| quality.codecs().contains(&"flac");

        assert!(asks_flac(StreamQuality::Lossless));
        assert!(!asks_flac(StreamQuality::High));
        assert!(!asks_flac(StreamQuality::Standard));
    }

    #[test]
    fn observed_codecs_map_to_decoder_hints() {
        let hint = |codec: &str| {
            StreamSource {
                url: "https://example.test/x".to_string(),
                codec: codec.to_string(),
                bitrate_kbps: 192,
                byte_len: None,
                is_preview: None,
                key: None,
            }
            .file_extension()
        };

        assert_eq!(hint("mp3"), Some("mp3"));
        assert_eq!(hint("aac-mp4"), Some("m4a"));
        assert_eq!(hint("aac"), Some("aac"));
        assert_eq!(hint("opus-webm"), None);
    }

    #[test]
    fn the_default_quality_needs_no_entitlement() {
        assert_eq!(StreamQuality::default(), StreamQuality::Standard);
    }
}
