//! Client for [Enable Banking](https://enablebanking.com/docs/api/reference/),
//! a PSD2 aggregator, plus the mapping from its transactions to
//! [`RawTransaction`](pf_domain::RawTransaction). No storage and no policy
//! (when to sync, dedup): that is in the service crate.
//!
//! Errors never contain the token, the private key or transaction data.

mod jwt;
mod map;
mod types;

use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use tracing::{info, warn};

pub use jwt::Signer;
pub use map::{Mapped, map_transactions};
pub use types::*;

pub const DEFAULT_API_URL: &str = "https://api.enablebanking.com";

/// Stops a misbehaving bank from paging forever.
const MAX_PAGES: usize = 1_000;

/// Waits before asking again for a page the bank failed to give. Few, as
/// each request can count towards the bank's daily limit.
const RETRY_WAITS: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(8), Duration::from_secs(20)];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Key(String),
    #[error("could not reach Enable Banking: {0}")]
    Network(String),
    #[error("{message} ({code})")]
    Api {
        /// `error` in the response, e.g. `EXPIRED_SESSION`, or the HTTP status.
        code: String,
        message: String,
    },
    #[error("unexpected answer from Enable Banking: {0}")]
    Unexpected(String),
}

impl Error {
    fn api_code(&self) -> Option<&str> {
        match self {
            Error::Api { code, .. } => Some(code),
            _ => None,
        }
    }

    /// The consent is over: the user has to authorise access at the bank again.
    pub fn needs_consent(&self) -> bool {
        matches!(
            self.api_code(),
            Some("EXPIRED_SESSION" | "REVOKED_SESSION" | "CLOSED_SESSION" | "SESSION_DOES_NOT_EXIST")
        )
    }

    /// The bank's daily limit on unattended requests was reached.
    pub fn rate_limited(&self) -> bool {
        matches!(self.api_code(), Some("ASPSP_RATE_LIMIT_EXCEEDED" | "429"))
    }

    /// The bank's service failed just now; the same request often works
    /// seconds later.
    fn temporary(&self) -> bool {
        matches!(self.api_code(), Some("ASPSP_ERROR" | "ASPSP_TIMEOUT"))
    }

    fn wrong_period(&self) -> bool {
        self.api_code() == Some("WRONG_TRANSACTIONS_PERIOD")
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub struct Client {
    http: reqwest::Client,
    base: Url,
    signer: Signer,
    retry_waits: Vec<Duration>,
}

impl Client {
    pub fn new(api_url: &str, signer: Signer) -> Result<Self> {
        // Fails only if a provider is already installed, which is fine too.
        // Deprecated in favour of aws-lc-rs, which needs a C toolchain to build.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(90)) // some banks are slow
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(network)?;
        let base = Url::parse(api_url).map_err(|e| Error::Unexpected(format!("invalid API address: {e}")))?;
        Ok(Self { http, base, signer, retry_waits: RETRY_WAITS.to_vec() })
    }

    /// Changes how long to wait before each retry, e.g. in tests.
    pub fn with_retry_waits(mut self, waits: Vec<Duration>) -> Self {
        self.retry_waits = waits;
        self
    }

    fn url(&self, path: &[&str], query: &[(&str, &str)]) -> Result<Url> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| Error::Unexpected("invalid API address".into()))?
            .pop_if_empty()
            .extend(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok(url)
    }

    async fn send<T: DeserializeOwned>(&self, method: Method, url: Url, body: Option<serde_json::Value>) -> Result<T> {
        // Without the ids in the middle of the path, or the query.
        let mut path = url.path_segments().into_iter().flatten();
        let what = [path.next(), path.nth(1)].into_iter().flatten().collect::<Vec<_>>().join("/…/");
        let what = format!("{method} {what}");
        let result = self.exchange(method, url, body).await;
        if let Err(e) = &result {
            warn!("Enable Banking request failed: {what}: {e}");
        }
        result
    }

    async fn exchange<T: DeserializeOwned>(
        &self,
        method: Method,
        url: Url,
        body: Option<serde_json::Value>,
    ) -> Result<T> {
        let mut request = self.http.request(method, url).bearer_auth(self.signer.token(Utc::now())?);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(network)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(network)?;
        if !status.is_success() {
            let body: ErrorBody = serde_json::from_slice(&bytes).unwrap_or_default();
            return Err(Error::Api {
                message: body.text(),
                code: body.error.unwrap_or_else(|| status.as_u16().to_string()),
            });
        }
        // serde's message can quote a value, so only say where it failed.
        serde_json::from_slice(&bytes)
            .map_err(|e| Error::Unexpected(format!("invalid JSON at line {} column {}", e.line(), e.column())))
    }

    /// Banks available for personal accounts in a country (`PT`).
    pub async fn banks(&self, country: &str) -> Result<Vec<Bank>> {
        let url = self.url(&["aspsps"], &[("country", country), ("psu_type", "personal")])?;
        Ok(self.send::<BanksBody>(Method::GET, url, None).await?.aspsps)
    }

    /// Starts a consent. Returns the address where the user authorises it.
    pub async fn start_authorisation(
        &self,
        bank: &BankId,
        valid_until: DateTime<Utc>,
        state: &str,
        redirect_url: &str,
    ) -> Result<String> {
        let body = serde_json::json!({
            "access": { "valid_until": valid_until.to_rfc3339(), "balances": true, "transactions": true },
            "aspsp": bank,
            "state": state,
            "redirect_url": redirect_url,
            "psu_type": "personal",
        });
        let url = self.send::<AuthBody>(Method::POST, self.url(&["auth"], &[])?, Some(body)).await?.url;
        // It gets opened in the browser: never anything but a web page.
        match Url::parse(&url) {
            Ok(u) if u.scheme() == "https" => Ok(url),
            _ => Err(Error::Unexpected("the authorisation address isn't an https address".into())),
        }
    }

    /// Exchanges the code from the redirect for a session.
    pub async fn create_session(&self, code: &str) -> Result<Session> {
        self.send(Method::POST, self.url(&["sessions"], &[])?, Some(serde_json::json!({ "code": code }))).await
    }

    /// Ends the consent.
    pub async fn delete_session(&self, session_id: &str) -> Result<()> {
        let url = self.url(&["sessions", session_id], &[])?;
        self.send::<serde_json::Value>(Method::DELETE, url, None).await.map(|_| ())
    }

    /// Every transaction since `from`, or as far back as the bank allows.
    pub async fn transactions(&self, account_uid: &str, from: Option<NaiveDate>) -> Result<Vec<Transaction>> {
        let Some(from) = from else { return self.fetch(account_uid, &[("strategy", "longest")]).await };
        let from = from.to_string();
        match self.fetch(account_uid, &[("date_from", &from)]).await {
            // Older than the bank serves: take what it has.
            Err(e) if e.wrong_period() => {
                self.fetch(account_uid, &[("date_from", &from), ("strategy", "longest")]).await
            }
            other => other,
        }
    }

    /// One page, asked for again if the bank's service fails: otherwise a
    /// single failure would waste all the pages before it.
    async fn page(&self, url: Url) -> Result<TransactionsBody> {
        for wait in &self.retry_waits {
            match self.send(Method::GET, url.clone(), None).await {
                Err(e) if e.temporary() => {
                    info!("trying again in {} s", wait.as_secs());
                    tokio::time::sleep(*wait).await;
                }
                other => return other,
            }
        }
        self.send(Method::GET, url, None).await
    }

    async fn fetch(&self, account_uid: &str, query: &[(&str, &str)]) -> Result<Vec<Transaction>> {
        let mut all = Vec::new();
        let mut key: Option<String> = None;
        for number in 1..=MAX_PAGES {
            let mut query = query.to_vec();
            if let Some(key) = &key {
                query.push(("continuation_key", key));
            }
            let url = self.url(&["accounts", account_uid, "transactions"], &query)?;
            let page = self.page(url).await?;
            all.extend(page.transactions);
            // An empty page can still have a next one.
            match page.continuation_key.filter(|k| !k.is_empty()) {
                None => {
                    info!("the bank sent {} transactions in {number} pages", all.len());
                    return Ok(all);
                }
                next => key = next,
            }
        }
        Err(Error::Unexpected("the bank never stopped sending pages".into()))
    }
}

/// The address is dropped from the message: it can contain account ids.
fn network(e: reqwest::Error) -> Error {
    let e = e.without_url();
    let mut message = e.to_string();
    let mut source = std::error::Error::source(&e);
    while let Some(s) = source {
        message = format!("{message}: {s}");
        source = s.source();
    }
    Error::Network(message)
}

/// What the bank's redirect carries back, from the full address the browser
/// ended up at.
#[derive(Debug, PartialEq, Eq)]
pub struct Redirect {
    pub state: String,
    /// The code, or why the bank or the user refused.
    pub outcome: std::result::Result<String, String>,
}

pub fn parse_redirect(address: &str) -> Option<Redirect> {
    let url = Url::parse(address.trim()).ok()?;
    let get = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    let state = get("state")?;
    let outcome = match (get("error"), get("code")) {
        (Some(error), _) => Err(get("error_description").unwrap_or(error)),
        (None, Some(code)) => Ok(code),
        (None, None) => return None,
    };
    Some(Redirect { state, outcome })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_redirect() {
        assert_eq!(
            parse_redirect(" https://localhost/pf?state=s1&code=a%2Bb \n"),
            Some(Redirect { state: "s1".into(), outcome: Ok("a+b".into()) })
        );
        assert_eq!(
            parse_redirect("https://localhost/pf?state=s1&error=access_denied&error_description=Cancelled+by+user"),
            Some(Redirect { state: "s1".into(), outcome: Err("Cancelled by user".into()) })
        );
        assert_eq!(parse_redirect("https://localhost/pf?code=x"), None);
        assert_eq!(parse_redirect("not an address"), None);
    }

    #[test]
    fn classifies_errors() {
        let api = |code: &str| Error::Api { code: code.into(), message: "x".into() };
        assert!(api("EXPIRED_SESSION").needs_consent());
        assert!(!api("401").needs_consent(), "401 alone can be a bad key");
        assert!(api("ASPSP_RATE_LIMIT_EXCEEDED").rate_limited());
    }
}
