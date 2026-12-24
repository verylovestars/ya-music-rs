//! Lyrics, similar tracks, artist pages, the chart and search suggestions.

use reqwest::header::HeaderMap;

use super::Client;
use crate::catalog::{
    ArtistAlbums, ArtistInfo, ArtistOverview, ArtistTracks, ChartEntry, ChartResult, Lyrics,
    LyricsFormat, LyricsInfo, Page, SimilarArtists, SimilarTracks, Suggestions,
};
use crate::endpoints::build_http_client;
use crate::error::Error;
use crate::library::{Album, Artist};
use crate::runtime::run_on_runtime;
use crate::track::Track;

/// How many items an artist page holds unless asked otherwise.
pub const ARTIST_PAGE_SIZE: u32 = 20;

impl Client {
    /// A track's lyrics. Needs a token.
    ///
    /// Fails with [`Error::NotFound`] or a service error when the track has no
    /// lyrics, or none in this format.
    pub async fn lyrics(&self, track_id: &str, format: LyricsFormat) -> Result<Lyrics, Error> {
        self.require_token()?;

        let request = self.endpoints.lyrics(track_id, format.param());
        let info: LyricsInfo = self.fetch(request, "the lyrics").await?;
        if info.download_url.is_empty() {
            return Err(Error::NotFound(format!("lyrics for track {track_id}")));
        }

        // The file is on a storage host, which must not see the token.
        let url = info.download_url;
        let text = run_on_runtime(async move {
            let response = build_http_client(HeaderMap::new())?
                .get(url)
                .send()
                .await?
                .error_for_status()?;

            Ok::<_, Error>(response.text().await?)
        })
        .await??;

        Ok(Lyrics {
            text,
            format,
            writers: info.writers,
        })
    }

    /// Tracks the service finds similar to this one. Works without a token.
    pub async fn similar_tracks(&self, track_id: &str) -> Result<Vec<Track>, Error> {
        let request = self.endpoints.similar_tracks(track_id);
        let answer: SimilarTracks = self.fetch(request, "the similar tracks").await?;

        Ok(answer.into_tracks())
    }

    /// Completions for a partly typed search query. Works without a token.
    pub async fn search_suggestions(&self, part: &str) -> Result<Vec<String>, Error> {
        if part.trim().is_empty() {
            return Ok(Vec::new());
        }

        let request = self.endpoints.search_suggest(part);
        let answer: Suggestions = self.fetch(request, "the search suggestions").await?;

        Ok(answer.into_list())
    }

    /// What an artist's page shows, in one request. Works without a token.
    pub async fn artist_overview(&self, artist_id: u64) -> Result<ArtistOverview, Error> {
        let request = self.endpoints.artist_overview(artist_id);
        let answer: ArtistInfo = self.fetch(request, "the artist").await?;

        answer
            .into_overview()
            .ok_or_else(|| Error::NotFound(format!("artist {artist_id}")))
    }

    /// Artists the service finds similar to this one. Works without a token.
    pub async fn similar_artists(&self, artist_id: u64) -> Result<Vec<Artist>, Error> {
        let request = self.endpoints.similar_artists(artist_id);
        let answer: SimilarArtists = self.fetch(request, "the similar artists").await?;

        Ok(answer.into_artists())
    }

    /// The chart, from the first place down. Works without a token.
    ///
    /// `region` is `"world"`, or a country the service has a chart for, such as
    /// `"russia"`. `None` is the chart of the country the request comes from.
    pub async fn chart(&self, region: Option<&str>) -> Result<Vec<ChartEntry>, Error> {
        let answer: ChartResult = self
            .fetch(self.endpoints.chart(region), "the chart")
            .await?;

        Ok(answer.into_entries())
    }

    /// One page of an artist's tracks, most popular first. Pages start at 0.
    /// Works without a token.
    pub async fn artist_tracks(&self, artist_id: u64, page: u32) -> Result<Page<Track>, Error> {
        let request = self
            .endpoints
            .artist_tracks(artist_id, page, ARTIST_PAGE_SIZE);
        let answer: ArtistTracks = self.fetch(request, "the artist's tracks").await?;

        Ok(answer.into_page())
    }

    /// One page of an artist's own albums, newest first. Pages start at 0. Works
    /// without a token.
    pub async fn artist_albums(&self, artist_id: u64, page: u32) -> Result<Page<Album>, Error> {
        let request = self
            .endpoints
            .artist_albums(artist_id, page, ARTIST_PAGE_SIZE);
        let answer: ArtistAlbums = self.fetch(request, "the artist's albums").await?;

        Ok(answer.into_page())
    }
}
