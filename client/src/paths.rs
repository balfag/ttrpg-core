//! Every file the client writes lives under `<exe dir>/data`. Nothing goes to
//! the user profile, the registry or the system temp directory, so the app
//! stays portable: copy or delete the folder and that is the whole install.

use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Directories owned by one installation of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirs {
    /// `<exe dir>/data`.
    pub root: PathBuf,
    /// Client settings and caches.
    pub client: PathBuf,
    /// Data directory handed to the embedded server (database, assets, certificate).
    pub server: PathBuf,
    /// Where the embedded server binary is unpacked before it runs.
    pub runtime: PathBuf,
    /// Log files.
    pub logs: PathBuf,
    /// Replacement for the system temp directory, for this process and its children.
    pub tmp: PathBuf,
    /// Game system packages, one folder each.
    pub systems: PathBuf,
}

impl DataDirs {
    /// Directories next to the running executable.
    pub fn beside_exe() -> Result<Self> {
        let exe = std::env::current_exe().context("locate the running executable")?;
        let dir = exe
            .parent()
            .with_context(|| format!("executable {} has no parent directory", exe.display()))?;
        Ok(Self::under(dir))
    }

    /// Directories under `base/data`.
    pub fn under(base: &Path) -> Self {
        let root = base.join("data");
        Self {
            client: root.join("client"),
            server: root.join("server"),
            runtime: root.join("runtime"),
            logs: root.join("logs"),
            tmp: root.join("tmp"),
            systems: root.join("systems"),
            root,
        }
    }

    /// Creates every directory that does not exist yet.
    pub fn create_all(&self) -> io::Result<()> {
        for dir in [
            &self.client,
            &self.server,
            &self.runtime,
            &self.logs,
            &self.tmp,
            &self.systems,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Path of the client settings file.
    pub fn settings_file(&self) -> PathBuf {
        self.client.join("settings.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_dirs_stay_inside_the_base_folder() {
        let base = Path::new("portable-root");
        let dirs = DataDirs::under(base);
        for dir in [
            &dirs.root,
            &dirs.client,
            &dirs.server,
            &dirs.runtime,
            &dirs.logs,
            &dirs.tmp,
            &dirs.systems,
        ] {
            assert!(
                dir.starts_with(base.join("data")),
                "{} escapes the base",
                dir.display()
            );
        }
        assert!(dirs.settings_file().starts_with(&dirs.client));
    }

    #[test]
    fn create_all_makes_the_tree() {
        let base = std::env::temp_dir().join(format!("ttrpg-core-paths-{}", std::process::id()));
        let dirs = DataDirs::under(&base);
        dirs.create_all().unwrap();
        assert!(dirs.runtime.is_dir() && dirs.tmp.is_dir());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
