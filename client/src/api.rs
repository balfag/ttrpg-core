//! HTTP client for the server's REST API (docs/architecture/protocol.md).

use std::time::Duration;

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::Agent;

const SESSION_COOKIE: &str = "ttrpg_core_session";
/// The largest picture the client downloads; the server takes up to 50 MB.
const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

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
    /// Game system package of the campaign.
    #[serde(default)]
    pub system_id: Option<String>,
}

/// A character of a campaign; `values` are the editable fields by field id.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    pub id: String,
    pub system_id: String,
    pub name: String,
    pub values: crate::system::engine::Values,
    /// The computed fields as the GM's client last reported them.
    #[serde(default)]
    pub computed: crate::system::engine::Values,
    /// The participant it belongs to; `None` for the GM's own.
    #[serde(default)]
    pub owner_player_id: Option<String>,
    /// Unix ms of the last change of `values`.
    #[serde(default)]
    pub updated_at: i64,
}

/// The outcome of a sheet action for the campaign chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAction {
    pub system_id: String,
    pub action_id: String,
    pub label: String,
    pub character: String,
    pub lines: Vec<String>,
    pub rolls: Vec<crate::system::dice::Roll>,
}

/// A chat message as far as the client shows it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub author_player_id: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub roll: Option<ChatRoll>,
    #[serde(default)]
    pub action: Option<ChatAction>,
    #[serde(default)]
    pub handout: Option<ChatHandout>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatRoll {
    pub formula: String,
    pub label: String,
    #[serde(default)]
    pub result: Option<RollResult>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RollResult {
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatHandout {
    pub title: String,
    /// A wiki document fragment.
    #[serde(default)]
    pub content: serde_json::Value,
}

/// An active game session; `link` is the game link players open.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GameSession {
    pub id: String,
    pub link: String,
}

/// An uploaded picture.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

#[derive(Clone)]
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

    /// A client for a server this client already signed in to.
    pub fn with_session(base_url: &str, cookie: &str) -> Self {
        let mut api = Self::new(base_url);
        api.cookie = Some(cookie.to_owned());
        api
    }

    /// `host:port` of the server, without the scheme.
    pub fn authority(&self) -> &str {
        self.base
            .split_once("://")
            .map_or(self.base.as_str(), |(_, rest)| rest)
    }

    /// The session cookie (`name=value`) once signed in.
    pub fn cookie(&self) -> Option<&str> {
        self.cookie.as_deref()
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

    /// Chooses the campaign's game system.
    pub fn set_campaign_system(&self, campaign_id: &str, system_id: &str) -> Result<Campaign> {
        let body = serde_json::json!({ "systemId": system_id });
        self.send(
            "PUT",
            &format!("/api/campaigns/{campaign_id}/system"),
            Some(&body),
        )
    }

    pub fn characters(&self, campaign_id: &str) -> Result<Vec<Character>> {
        self.send::<Vec<Character>>(
            "GET",
            &format!("/api/campaigns/{campaign_id}/characters"),
            None,
        )
    }

    pub fn create_character(
        &self,
        campaign_id: &str,
        system_id: &str,
        name: &str,
        values: &crate::system::engine::Values,
    ) -> Result<Character> {
        let body = serde_json::json!({ "systemId": system_id, "name": name, "values": values });
        self.send(
            "POST",
            &format!("/api/campaigns/{campaign_id}/characters"),
            Some(&body),
        )
    }

    pub fn update_character(
        &self,
        id: &str,
        name: &str,
        values: &crate::system::engine::Values,
    ) -> Result<Character> {
        let body = serde_json::json!({ "name": name, "values": values });
        self.send("PUT", &format!("/api/characters/{id}"), Some(&body))
    }

    /// Gives a character to a participant; `""` gives it back to the GM.
    pub fn set_character_owner(&self, id: &str, player_id: &str) -> Result<Character> {
        let body = serde_json::json!({ "playerId": player_id });
        self.send("PUT", &format!("/api/characters/{id}/owner"), Some(&body))
    }

    pub fn delete_character(&self, id: &str) -> Result<()> {
        let resp = self
            .with_cookie(
                self.agent
                    .delete(format!("{}/api/characters/{id}", self.base)),
            )
            .call()
            .context("DELETE /api/characters/{id}")?;
        check_status(resp).map(|_| ())
    }

    pub fn post_action(&self, campaign_id: &str, action: &ChatAction) -> Result<ChatMessage> {
        let body = serde_json::to_value(action)?;
        self.send(
            "POST",
            &format!("/api/campaigns/{campaign_id}/actions"),
            Some(&body),
        )
    }

    pub fn chat(&self, campaign_id: &str) -> Result<Vec<ChatMessage>> {
        self.send::<Vec<ChatMessage>>(
            "GET",
            &format!("/api/campaigns/{campaign_id}/chat?limit=100"),
            None,
        )
    }

    /// The body of a GET, such as an asset's picture.
    pub fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let resp = self
            .with_cookie(self.agent.get(format!("{}{path}", self.base)))
            .call()
            .with_context(|| format!("GET {path}"))?;
        let mut resp = check_status(resp)?;
        resp.body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .read_to_vec()
            .with_context(|| format!("read {path}"))
    }

    /// Uploads a picture of the campaign (`kind`: map, token, ...).
    pub fn upload_asset(
        &self,
        campaign_id: &str,
        kind: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<Asset> {
        let boundary = format!("ttrpg-core-{}", random_password()?);
        let name: String = file_name
            .chars()
            .filter(|c| !matches!(c, '"' | '\\' | '\r' | '\n'))
            .collect();
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"kind\"\r\n\r\n{kind}\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        );
        let mut body = head.into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let path = format!("/api/campaigns/{campaign_id}/assets");
        let resp = self
            .with_cookie(self.agent.post(format!("{}{path}", self.base)))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .send(&body[..])
            .with_context(|| format!("POST {path}"))?;
        read_json(resp)
    }

    fn send<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<T> {
        let url = format!("{}{path}", self.base);
        let resp = match (method, body) {
            ("GET", _) => self.with_cookie(self.agent.get(&url)).call(),
            ("POST", Some(b)) => self.with_cookie(self.agent.post(&url)).send_json(b),
            ("PUT", Some(b)) => self.with_cookie(self.agent.put(&url)).send_json(b),
            _ => anyhow::bail!("unsupported request {method} {path}"),
        }
        .with_context(|| format!("{method} {path}"))?;
        read_json(resp)
    }

    /// Any JSON request: the answer's JSON, or `Null` for an empty one.
    pub fn json(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value> {
        let url = format!("{}{path}", self.base);
        let resp = match (method, body) {
            ("GET", _) => self.with_cookie(self.agent.get(&url)).call(),
            ("DELETE", _) => self.with_cookie(self.agent.delete(&url)).call(),
            ("POST", Some(b)) => self.with_cookie(self.agent.post(&url)).send_json(b),
            ("POST", None) => self.with_cookie(self.agent.post(&url)).send_empty(),
            ("PUT", Some(b)) => self.with_cookie(self.agent.put(&url)).send_json(b),
            ("PATCH", Some(b)) => self.with_cookie(self.agent.patch(&url)).send_json(b),
            _ => anyhow::bail!("unsupported request {method} {path}"),
        }
        .with_context(|| format!("{method} {path}"))?;
        let mut resp = check_status(resp)?;
        if resp.status().as_u16() == 204 {
            return Ok(serde_json::Value::Null);
        }
        resp.body_mut()
            .read_json()
            .context("decode the server response")
    }

    /// Starts a game session in the campaign, ending any other one.
    pub fn start_game_session(&self, campaign_id: &str) -> Result<GameSession> {
        let resp = self
            .with_cookie(self.agent.post(format!(
                "{}/api/campaigns/{campaign_id}/game-sessions",
                self.base
            )))
            .send_empty()
            .context("POST /api/campaigns/{id}/game-sessions")?;
        read_json(resp)
    }

    pub fn end_game_session(&self, session_id: &str) -> Result<()> {
        let resp = self
            .with_cookie(
                self.agent
                    .post(format!("{}/api/game-sessions/{session_id}/end", self.base)),
            )
            .send_empty()
            .context("POST /api/game-sessions/{id}/end")?;
        check_status(resp).map(|_| ())
    }

    /// LAN addresses players can use, best first.
    pub fn lan_hosts(&self) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Addresses {
            hosts: Vec<String>,
        }
        let resp = self
            .with_cookie(self.agent.get(format!("{}/api/net/addresses", self.base)))
            .call()
            .context("GET /api/net/addresses")?;
        Ok(read_json::<Addresses>(resp)?.hosts)
    }

    fn with_cookie<B>(&self, req: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        match &self.cookie {
            Some(cookie) => req.header("Cookie", cookie),
            None => req,
        }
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
