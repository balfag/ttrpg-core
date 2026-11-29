//! The player's identity: a random UUID made on the first run and kept in
//! `data/client/identity.json`. The client derives a separate login and
//! password for every GM server from it, so no GM learns credentials that
//! work on another GM's server.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::invite::hex;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub id: String,
}

/// Login and password for one GM server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub login: String,
    pub password: String,
}

impl Identity {
    /// Reads the identity, creating it on the first run.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let identity = Self { id: new_uuid()? };
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, serde_json::to_vec_pretty(&identity)?)
                    .with_context(|| format!("write {}", tmp.display()))?;
                std::fs::rename(&tmp, path)
                    .with_context(|| format!("move {} into place", tmp.display()))?;
                Ok(identity)
            }
            Err(err) => Err(err).with_context(|| format!("read {}", path.display())),
        }
    }

    /// Credentials for the server whose certificate has this fingerprint.
    pub fn credentials(&self, cert_sha256: &[u8; 32]) -> Credentials {
        let derive = |purpose: &str| {
            let mut hasher = Sha256::new();
            hasher.update(b"ttrpg-core/");
            hasher.update(purpose.as_bytes());
            hasher.update([0]);
            hasher.update(self.id.as_bytes());
            hasher.update([0]);
            hasher.update(cert_sha256);
            hex(&hasher.finalize())
        };
        Credentials {
            // The server accepts logins of 3 to 32 characters [a-z0-9_.-].
            login: format!("p{}", &derive("login")[..31]),
            password: derive("password"),
        }
    }
}

/// Random UUID version 4.
fn new_uuid() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|err| anyhow::anyhow!("system randomness: {err}"))?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_created_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("ttrpg-core-identity-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("identity.json");
        let first = Identity::load_or_create(&path).unwrap();
        assert_eq!(first.id.len(), 36);
        assert_eq!(&first.id[14..15], "4");
        assert_eq!(Identity::load_or_create(&path).unwrap(), first);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn credentials_differ_per_server_and_fit_the_rules() {
        let me = Identity {
            id: "5f1c2b3a-0000-4000-8000-000000000000".into(),
        };
        let a = me.credentials(&[1; 32]);
        let b = me.credentials(&[2; 32]);
        assert_ne!(a, b);
        assert_eq!(a, me.credentials(&[1; 32]));
        assert_eq!(a.login.len(), 32);
        assert!(
            a.login
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        );
        assert_eq!(a.password.len(), 64);
        assert!(!a.password.contains(&a.login[1..]));
    }
}
