//! Invites the GM sends to players: the game link the server issued plus the
//! fingerprint of the GM's TLS certificate, so the player's client can trust
//! that one self-signed certificate and nothing else.
//!
//! Format: `https://<host>:<port>/play/<token>#sha256=<64 hex digits>`.
//! It stays a valid game link, so a browser ignores the fragment.

/// A parsed invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// Host as written in the link: an IP address or a name, without brackets.
    pub host: String,
    pub port: u16,
    pub token: String,
    pub cert_sha256: [u8; 32],
}

impl Invite {
    /// Builds an invite from the server's game link and the certificate
    /// fingerprint in hex. `None` if either is malformed.
    pub fn from_link(link: &str, cert_sha256_hex: &str) -> Option<Self> {
        let (host, port, token) = parse_link(link)?;
        Some(Self {
            host,
            port,
            token,
            cert_sha256: parse_hex32(cert_sha256_hex)?,
        })
    }

    /// Parses an invite pasted by a player; surrounding spaces are ignored.
    pub fn parse(text: &str) -> Option<Self> {
        let (link, fragment) = text.trim().split_once('#')?;
        let fingerprint = fragment.strip_prefix("sha256=")?;
        Self::from_link(link, fingerprint)
    }

    /// The same invite with another host, for GMs with several addresses.
    pub fn with_host(&self, host: &str) -> Self {
        Self {
            host: host.to_owned(),
            ..self.clone()
        }
    }

    /// `host:port` for connecting, with brackets around IPv6 addresses.
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Text the GM copies and sends.
    pub fn to_text(&self) -> String {
        format!(
            "https://{}/play/{}#sha256={}",
            self.authority(),
            self.token,
            hex(&self.cert_sha256)
        )
    }
}

/// Splits `https://host:port/play/token` into its parts.
fn parse_link(link: &str) -> Option<(String, u16, String)> {
    let rest = link.strip_prefix("https://")?;
    let (authority, path) = rest.split_once('/')?;
    let token = path.strip_prefix("play/")?;
    if token.is_empty()
        || !token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    {
        return None;
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (host, port) = v6.split_once("]:")?;
            (host, port)
        }
        None => authority.rsplit_once(':')?,
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_owned(), port.parse().ok()?, token.to_owned()))
}

fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn round_trips_through_text() {
        let invite = Invite::from_link("https://192.168.1.5:7777/play/AbC-d_9", FP).unwrap();
        assert_eq!(invite.host, "192.168.1.5");
        assert_eq!(invite.port, 7777);
        assert_eq!(invite.token, "AbC-d_9");
        let text = invite.to_text();
        assert_eq!(
            text,
            format!("https://192.168.1.5:7777/play/AbC-d_9#sha256={FP}")
        );
        assert_eq!(Invite::parse(&format!("  {text}\n")), Some(invite));
    }

    #[test]
    fn handles_ipv6_and_other_hosts() {
        let invite = Invite::from_link("https://[fd00::5]:7777/play/t", FP).unwrap();
        assert_eq!(invite.host, "fd00::5");
        assert_eq!(invite.authority(), "[fd00::5]:7777");
        let moved = invite.with_host("10.0.0.3");
        assert_eq!(moved.authority(), "10.0.0.3:7777");
        assert_eq!(moved.token, "t");
    }

    #[test]
    fn rejects_what_is_not_an_invite() {
        for text in [
            "",
            "hello",
            "https://192.168.1.5:7777/play/t",
            "http://192.168.1.5:7777/play/t#sha256=".to_owned().as_str(),
            &format!("http://192.168.1.5:7777/play/t#sha256={FP}"),
            &format!("https://192.168.1.5/play/t#sha256={FP}"),
            &format!("https://192.168.1.5:7777/wiki/t#sha256={FP}"),
            &format!("https://192.168.1.5:7777/play/#sha256={FP}"),
            &format!("https://192.168.1.5:7777/play/a b#sha256={FP}"),
            "https://192.168.1.5:7777/play/t#sha256=abc",
            &format!("https://192.168.1.5:7777/play/t#md5={FP}"),
        ] {
            assert_eq!(Invite::parse(text), None, "{text:?}");
        }
    }
}
