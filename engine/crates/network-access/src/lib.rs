//! The only way out of the computer. No other crate makes a network connection, so what is sent, and where, can be
//! looked up in one place.

mod address;
mod incoming;
mod key;

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, ClientBuilder, RequestBuilder};

pub use address::{AddressProblem, ServiceAddress};
pub use incoming::Incoming;
pub use key::ServiceKey;

const CONNECTING_TAKES_AT_MOST: Duration = Duration::from_secs(20);

/// What a service knows by heart, such as its models, comes at once or not at all.
const A_LOOK_TAKES_AT_MOST: Duration = Duration::from_secs(30);

/// Services make a request wait in a queue for up to ten minutes before they start on it.
const AN_ANSWER_TAKES_AT_MOST: Duration = Duration::from_secs(600);

/// A connection that is gone is noticed after about a minute, however long an answer may take.
const SIGN_OF_LIFE_EVERY: Duration = Duration::from_secs(20);

/// What came back, whatever its status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    /// How long the service asks to wait.
    pub wait: Option<Duration>,
    pub body: Vec<u8>,
}

/// Why nothing came back. It holds nothing of what was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoReply {
    #[error("The service cannot be reached.")]
    NotReached,
    #[error("The service did not answer in time.")]
    TooSlow,
    #[error("The connection to the service broke off.")]
    BrokenOff,
}

#[derive(Clone)]
pub struct NetworkAccess {
    client: Client,
    /// Past any proxy, for services on this computer.
    without_proxy: Client,
    /// How long it waits for an answer.
    patience: Duration,
}

impl NetworkAccess {
    /// `None` when the system gives no secure connections at all.
    pub fn new() -> Option<Self> {
        Self::waiting_at_most(AN_ANSWER_TAKES_AT_MOST)
    }

    /// For tests: with less patience.
    #[doc(hidden)]
    pub fn waiting_at_most(limit: Duration) -> Option<Self> {
        Some(Self {
            client: settings(limit).build().ok()?,
            without_proxy: settings(limit).no_proxy().build().ok()?,
            patience: limit,
        })
    }

    /// Sends `body`, which is JSON, to `path` of the service, and the key only there.
    pub async fn post(
        &self,
        address: &ServiceAddress,
        path: &str,
        key: Option<&ServiceKey>,
        body: Vec<u8>,
    ) -> Result<Reply, NoReply> {
        let request = self
            .client_for(address)
            .post(address.with(path))
            .header(CONTENT_TYPE, "application/json")
            .body(body);
        reply_to(request, key).await
    }

    /// Asks for what is at `path` of the service, and sends the key only there.
    pub async fn get(
        &self,
        address: &ServiceAddress,
        path: &str,
        key: Option<&ServiceKey>,
    ) -> Result<Reply, NoReply> {
        let request = self
            .client_for(address)
            .get(address.with(path))
            .timeout(A_LOOK_TAKES_AT_MOST);
        reply_to(request, key).await
    }

    fn client_for(&self, address: &ServiceAddress) -> &Client {
        if address.is_on_this_computer() {
            &self.without_proxy
        } else {
            &self.client
        }
    }
}

async fn reply_to(mut request: RequestBuilder, key: Option<&ServiceKey>) -> Result<Reply, NoReply> {
    request = request.header(ACCEPT, "application/json");
    if let Some(key) = key {
        request = request.bearer_auth(key.secret());
    }
    let reply = request.send().await.map_err(|error| sorted(&error))?;
    Ok(Reply {
        status: reply.status().as_u16(),
        wait: wait_asked_for(reply.headers()),
        body: reply
            .bytes()
            .await
            .map_err(|error| sorted(&error))?
            .to_vec(),
    })
}

fn settings(limit: Duration) -> ClientBuilder {
    Client::builder()
        // Another address than the user's own gets neither the key nor the text.
        .redirect(Policy::none())
        .connect_timeout(CONNECTING_TAKES_AT_MOST)
        .timeout(limit)
        .tcp_keepalive(SIGN_OF_LIFE_EVERY)
        .tcp_keepalive_interval(SIGN_OF_LIFE_EVERY)
        .tcp_keepalive_retries(2)
}

fn sorted(error: &reqwest::Error) -> NoReply {
    if error.is_connect() || error.is_builder() {
        NoReply::NotReached
    } else if error.is_timeout() {
        NoReply::TooSlow
    } else {
        NoReply::BrokenOff
    }
}

fn wait_asked_for(headers: &HeaderMap) -> Option<Duration> {
    let number = |name: &str| {
        let value = headers.get(name)?.to_str().ok()?.trim().parse::<f64>();
        value.ok().filter(|value| (0.0..1e9).contains(value))
    };
    number("retry-after-ms")
        .map(|milliseconds| Duration::from_secs_f64(milliseconds / 1000.0))
        .or_else(|| number(RETRY_AFTER.as_str()).map(Duration::from_secs_f64))
}
