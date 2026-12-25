use std::time::Duration;

use reqwest::header::{CONTENT_RANGE, HeaderMap, RANGE};
use reqwest::redirect::{Attempt, Policy};
use reqwest::{Client, Response, StatusCode};

use crate::address::is_on_this_computer;
use crate::{
    CONNECTING_TAKES_AT_MOST, NetworkAccess, NoReply, ServiceAddress, sorted, wait_asked_for,
};

/// A connection that brings nothing for so long is taken for a dead one.
const SILENT_AT_MOST: Duration = Duration::from_secs(60);

/// Places that give out large files send one on to the computer that has them.
const LEADS_ON_AT_MOST: usize = 5;

/// A file on its way here, piece by piece.
pub struct Incoming {
    response: Response,
}

impl NetworkAccess {
    /// Fetches a file that is there for everybody, from its byte number `from` on. Nothing goes out but the wish for it,
    /// so unlike elsewhere the answer may lead on to another address, as long as that is a secure one.
    pub async fn fetch(
        &self,
        address: &ServiceAddress,
        name: &str,
        from: u64,
    ) -> Result<Incoming, NoReply> {
        let mut settings = Client::builder()
            .redirect(Policy::custom(lead_on))
            .connect_timeout(CONNECTING_TAKES_AT_MOST)
            // A large file may take hours, so only silence counts.
            .read_timeout(self.patience.min(SILENT_AT_MOST));
        if address.is_on_this_computer() {
            settings = settings.no_proxy();
        }
        let client = settings.build().map_err(|error| sorted(&error))?;
        let mut request = client.get(address.with(name));
        if from > 0 {
            request = request.header(RANGE, format!("bytes={from}-"));
        }
        let response = request.send().await.map_err(|error| sorted(&error))?;
        Ok(Incoming { response })
    }
}

impl Incoming {
    pub fn status(&self) -> u16 {
        self.response.status().as_u16()
    }

    /// How long the other side asks to wait.
    pub fn wait(&self) -> Option<Duration> {
        wait_asked_for(self.response.headers())
    }

    /// The number of the byte that comes first. Not everybody goes on in the middle of a file.
    pub fn begins_at(&self) -> Option<u64> {
        match self.response.status() {
            StatusCode::OK => Some(0),
            StatusCode::PARTIAL_CONTENT => first_byte(self.response.headers()),
            _ => None,
        }
    }

    /// The next piece, or `None` after the last one.
    pub async fn next(&mut self) -> Result<Option<impl AsRef<[u8]> + use<>>, NoReply> {
        let piece = self.response.chunk().await;
        piece.map_err(|error| sorted(&error))
    }
}

fn lead_on(attempt: Attempt<'_>) -> reqwest::redirect::Action {
    let was_near = attempt.previous().first().is_some_and(is_on_this_computer);
    let is_secure =
        attempt.url().scheme() == "https" || (was_near && is_on_this_computer(attempt.url()));
    if attempt.previous().len() > LEADS_ON_AT_MOST || !is_secure {
        attempt.stop()
    } else {
        attempt.follow()
    }
}

/// From `bytes 100-199/3582`.
fn first_byte(headers: &HeaderMap) -> Option<u64> {
    let range = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let (first, _) = range.trim().strip_prefix("bytes ")?.split_once('-')?;
    first.trim().parse().ok()
}
