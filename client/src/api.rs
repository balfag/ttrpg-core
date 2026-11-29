//! HTTP client for the server's REST API (docs/architecture/protocol.md).

use std::time::Duration;

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::Agent;

const SESSION_COOKIE: &str = "ttrpg_core_session";

/// Login of the GM account the client creates on the first run. The GM
/// never types it: on this computer the client signs in with the one-time
/// token the server hands it.
pub const GM_LOGIN: &str = "master";

/// A REST error with the server's error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "server answered {} {}", self.status, self.code)
    }
}

impl std::error::Error for ApiError {}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub created_at: i64,
}

pub struct Api {
    agent: Agent,
    base: String,
    cookie: Option<String>,
}

impl Api {
    pub fn new(base_url: &str) -> Self {
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        Self {
            agent,
            base: base_url.trim_end_matches('/').to_owned(),
            cookie: None,
        }
    }

    /// Creates the GM account with a random password nobody needs to know.
    pub fn setup(&mut self, setup_token: &str) -> Result<()> {
        let password = random_password()?;
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Body<'a> {
            setup_token: &'a str,
            login: &'a str,
            password: &'a str,
        }
        self.sign_in(
            "/api/setup",
            &Body {
                setup_token,
                login: GM_LOGIN,
                password: &password,
            },
        )
    }

    /// Signs in as the GM with the server's one-time token.
    pub fn redeem_gm_token(&mut self, token: &str) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            token: &'a str,
        }
        self.sign_in("/api/auth/gm-token", &Body { token })
    }

    pub fn campaigns(&self) -> Result<Vec<Campaign>> {
        let mut req = self.agent.get(format!("{}/api/campaigns", self.base));
        if let Some(cookie) = &self.cookie {
            req = req.header("Cookie", cookie);
        }
        let resp = req.call().context("GET /api/campaigns")?;
        read_json(resp)
    }

    pub fn create_campaign(&self, name: &str) -> Result<Campaign> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
        }
        let mut req = self.agent.post(format!("{}/api/campaigns", self.base));
        if let Some(cookie) = &self.cookie {
            req = req.header("Cookie", cookie);
        }
        let resp = req
            .send_json(Body { name })
            .context("POST /api/campaigns")?;
        read_json(resp)
    }

    fn sign_in(&mut self, path: &str, body: &impl Serialize) -> Result<()> {
        let resp = self
            .agent
            .post(format!("{}{path}", self.base))
            .send_json(body)
            .with_context(|| format!("POST {path}"))?;
        let cookie = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(session_cookie);
        check_status(resp)?;
        self.cookie = Some(cookie.context("the server did not set a session cookie")?);
        Ok(())
    }
}

/// `name=value` of the session cookie from a `Set-Cookie` header.
fn session_cookie(header: &str) -> Option<String> {
    let pair = header.split(';').next()?.trim();
    let (name, value) = pair.split_once('=')?;
    (name == SESSION_COOKIE && !value.is_empty()).then(|| pair.to_owned())
}

fn check_status(
    mut resp: ureq::http::Response<ureq::Body>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let status = resp.status().as_u16();
    if status < 400 {
        return Ok(resp);
    }
    #[derive(Deserialize)]
    struct Envelope {
        error: Inner,
    }
    #[derive(Deserialize)]
    struct Inner {
        code: String,
    }
    let code = resp
        .body_mut()
        .read_json::<Envelope>()
        .map(|e| e.error.code)
        .unwrap_or_else(|_| "unknown".to_owned());
    Err(ApiError { status, code }.into())
}

fn read_json<T: DeserializeOwned>(resp: ureq::http::Response<ureq::Body>) -> Result<T> {
    let mut resp = check_status(resp)?;
    resp.body_mut()
        .read_json()
        .context("decode the server response")
}

fn random_password() -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|err| anyhow::anyhow!("system randomness: {err}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_session_cookie() {
        assert_eq!(
            session_cookie("ttrpg_core_session=abc123; Path=/; HttpOnly; SameSite=Lax"),
            Some("ttrpg_core_session=abc123".to_owned())
        );
        assert_eq!(session_cookie("other=1; Path=/"), None);
        assert_eq!(session_cookie("ttrpg_core_session=; Max-Age=0"), None);
    }

    #[test]
    fn random_passwords_are_long_and_differ() {
        let a = random_password().unwrap();
        let b = random_password().unwrap();
        assert_eq!(a.len(), 48);
        assert_ne!(a, b);
    }
}
