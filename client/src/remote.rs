//! A player's connection to a GM's server over TLS pinned to the certificate
//! fingerprint from the invite. The GM's certificate is self-signed
//! (ADR-0015), so instead of a certificate authority the client trusts
//! exactly the certificate whose SHA-256 the GM sent.
//!
//! Requests are a few small JSON calls, so they go over plain HTTP/1.0 on a
//! fresh TLS connection each: no chunked bodies, the server closes the
//! connection after the response.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::identity::Identity;
use crate::invite::Invite;

const TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_COOKIE: &str = "ttrpg_core_session";
/// Longest display name the server accepts, in characters.
pub const MAX_DISPLAY_NAME: usize = 64;

/// Why joining failed, as the join dialog explains it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    /// The GM's server could not be reached.
    Unreachable,
    /// The server presented a certificate other than the invite's.
    Certificate,
    /// The link is no longer valid: the game ended or the link was replaced.
    NoActiveGame,
    /// The GM removed this player from the campaign.
    Removed,
    /// The server rejected the display name.
    BadName,
    /// Anything else, with the server's error code or a description.
    Other(String),
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for JoinError {}

/// A player signed in to a GM's game.
pub struct Joined {
    pub campaign_name: String,
    /// The connection for the live table.
    pub remote: Remote,
}

/// Validates the invite's server, then signs in with this client's identity,
/// registering on the first visit under `display_name`.
pub fn join(identity: &Identity, invite: &Invite, display_name: &str) -> Result<Joined, JoinError> {
    let mut remote = Remote::new(invite);

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Link {
        campaign_name: String,
    }
    let link: Link = remote.get_json(&format!("/api/game-links/{}", invite.token))?;

    let creds = identity.credentials(&invite.cert_sha256);
    let login = serde_json::json!({
        "login": creds.login,
        "password": creds.password,
        "gameLink": invite.token,
    });
    match remote.post_json("/api/auth/login", &login) {
        Ok(()) => {}
        Err(JoinError::Other(code)) if code == "invalid_credentials" => {
            let register = serde_json::json!({
                "gameLink": invite.token,
                "login": creds.login,
                "password": creds.password,
                "displayName": display_name,
            });
            remote.post_json("/api/auth/register", &register)?;
        }
        Err(err) => return Err(err),
    }
    Ok(Joined {
        campaign_name: link.campaign_name,
        remote,
    })
}

/// HTTP client for one GM server.
#[derive(Clone)]
pub struct Remote {
    authority: String,
    server_name: Result<ServerName<'static>, String>,
    config: Arc<ClientConfig>,
    cookie: Option<String>,
}

impl Remote {
    pub fn new(invite: &Invite) -> Self {
        Self {
            authority: invite.authority(),
            server_name: ServerName::try_from(invite.host.clone()).map_err(|e| e.to_string()),
            config: pinned_config(invite.cert_sha256),
            cookie: None,
        }
    }

    pub fn get_json<T: DeserializeOwned>(&mut self, path: &str) -> Result<T, JoinError> {
        let resp = self.request("GET", path, None)?;
        serde_json::from_slice(&resp.body).map_err(|e| JoinError::Other(e.to_string()))
    }

    /// POSTs `body`; keeps the session cookie if the server sets one.
    pub fn post_json(&mut self, path: &str, body: &serde_json::Value) -> Result<(), JoinError> {
        let body = serde_json::to_vec(body).map_err(|e| JoinError::Other(e.to_string()))?;
        self.request("POST", path, Some(&body)).map(|_| ())
    }

    fn request(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Response, JoinError> {
        let raw = self.exchange(method, path, body).map_err(classify)?;
        let resp = Response::parse(&raw).ok_or(JoinError::Other("bad response".into()))?;
        if let Some(cookie) = resp.session_cookie() {
            self.cookie = Some(cookie);
        }
        if resp.status >= 400 {
            return Err(match resp.error_code().as_str() {
                "no_active_game" => JoinError::NoActiveGame,
                "removed" => JoinError::Removed,
                "bad_request" if path == "/api/auth/register" => JoinError::BadName,
                code => JoinError::Other(code.to_owned()),
            });
        }
        Ok(resp)
    }

    /// The body of a GET with the session, such as an asset's picture.
    pub fn get_bytes(&self, path: &str) -> Result<Vec<u8>, JoinError> {
        let raw = self.exchange("GET", path, None).map_err(classify)?;
        let resp = Response::parse(&raw).ok_or(JoinError::Other("bad response".into()))?;
        if resp.status >= 400 {
            return Err(JoinError::Other(resp.error_code()));
        }
        Ok(resp.body)
    }

    /// `host:port` of the GM's server.
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The session cookie once signed in.
    pub fn cookie(&self) -> Option<&str> {
        self.cookie.as_deref()
    }

    /// A TLS stream to the server, pinned to the invite's certificate.
    pub fn open(&self) -> io::Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>> {
        let name = self
            .server_name
            .clone()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let addr = self
            .authority
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no address"))?;
        let tcp = TcpStream::connect_timeout(&addr, TIMEOUT)?;
        tcp.set_read_timeout(Some(TIMEOUT))?;
        tcp.set_write_timeout(Some(TIMEOUT))?;
        let conn = rustls::ClientConnection::new(self.config.clone(), name)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(rustls::StreamOwned::new(conn, tcp))
    }

    fn exchange(&self, method: &str, path: &str, body: Option<&[u8]>) -> io::Result<Vec<u8>> {
        let mut tls = self.open()?;

        let mut head = format!(
            "{method} {path} HTTP/1.0\r\nHost: {}\r\nAccept: application/json\r\n",
            self.authority
        );
        if let Some(cookie) = &self.cookie {
            head.push_str(&format!("Cookie: {cookie}\r\n"));
        }
        if let Some(body) = body {
            head.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        head.push_str("\r\n");
        tls.write_all(head.as_bytes())?;
        if let Some(body) = body {
            tls.write_all(body)?;
        }
        tls.flush()?;

        let mut raw = Vec::new();
        match tls.read_to_end(&mut raw) {
            Ok(_) => {}
            // Some servers close without a TLS close_notify; the response is complete anyway.
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof && !raw.is_empty() => {}
            Err(err) => return Err(err),
        }
        Ok(raw)
    }
}

/// Maps an I/O error to what the player is told.
fn classify(err: io::Error) -> JoinError {
    let certificate = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .is_some_and(|e| matches!(e, rustls::Error::InvalidCertificate(_)));
    if certificate {
        JoinError::Certificate
    } else {
        JoinError::Unreachable
    }
}

struct Response {
    status: u16,
    set_cookies: Vec<String>,
    body: Vec<u8>,
}

impl Response {
    fn parse(raw: &[u8]) -> Option<Self> {
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&raw[..split]).ok()?;
        let mut lines = head.split("\r\n");
        let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
        let set_cookies = lines
            .filter_map(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, value)| value.trim().to_owned())
            .collect();
        Some(Self {
            status,
            set_cookies,
            body: raw[split + 4..].to_vec(),
        })
    }

    fn session_cookie(&self) -> Option<String> {
        self.set_cookies.iter().find_map(|header| {
            let pair = header.split(';').next()?.trim();
            let (name, value) = pair.split_once('=')?;
            (name == SESSION_COOKIE && !value.is_empty()).then(|| pair.to_owned())
        })
    }

    fn error_code(&self) -> String {
        #[derive(Deserialize)]
        struct Envelope {
            error: Inner,
        }
        #[derive(Deserialize)]
        struct Inner {
            code: String,
        }
        serde_json::from_slice::<Envelope>(&self.body)
            .map(|e| e.error.code)
            .unwrap_or_else(|_| format!("http_{}", self.status))
    }
}

/// TLS settings that accept only the certificate with this SHA-256.
fn pinned_config(cert_sha256: [u8; 32]) -> Arc<ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(PinnedCert {
        cert_sha256,
        provider: provider.clone(),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the ring provider supports the default TLS versions")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Arc::new(config)
}

#[derive(Debug)]
struct PinnedCert {
    cert_sha256: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        // The fingerprint names the exact certificate, so the host name and
        // the chain do not matter. The handshake signatures below still prove
        // the server holds its private key.
        let digest: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        if digest == self.cert_sha256 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_responses() {
        let raw = b"HTTP/1.0 401 Unauthorized\r\nContent-Type: application/json\r\nSet-Cookie: other=1\r\nset-cookie: ttrpg_core_session=abc; Path=/; Secure\r\n\r\n{\"error\":{\"code\":\"invalid_credentials\"}}";
        let resp = Response::parse(raw).unwrap();
        assert_eq!(resp.status, 401);
        assert_eq!(
            resp.session_cookie().as_deref(),
            Some("ttrpg_core_session=abc")
        );
        assert_eq!(resp.error_code(), "invalid_credentials");
        assert!(Response::parse(b"garbage").is_none());
    }
}
