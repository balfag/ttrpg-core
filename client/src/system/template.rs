//! The example package shipped inside the executable: installed on the first
//! run and copied as the starting point of a new system.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::package::{MANIFEST, SCRIPT};

const EXAMPLE_ID: &str = "example";
const FILES: &[(&str, &str)] = &[
    (MANIFEST, include_str!("../../systems/example/system.toml")),
    (
        SCRIPT,
        include_str!("../../systems/example/scripts/main.luau"),
    ),
    (
        "tests/basic.luau",
        include_str!("../../systems/example/tests/basic.luau"),
    ),
];

/// Installs the example into `systems/` when there are no packages yet.
pub fn install_example_if_empty(systems: &Path) -> Result<()> {
    if !super::package::list(systems).is_empty() {
        return Ok(());
    }
    write_package(&systems.join(EXAMPLE_ID), EXAMPLE_ID, None)
}

/// Creates a new package `id` from the example, named `name`.
pub fn create(systems: &Path, id: &str, name: &str) -> Result<PathBuf> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !valid {
        bail!("id {id:?}: use lowercase letters, digits, - and _, starting with a letter");
    }
    let dir = systems.join(id);
    if dir.exists() {
        bail!("a system {id:?} already exists");
    }
    write_package(&dir, id, Some(name))?;
    Ok(dir)
}

fn write_package(dir: &Path, id: &str, name: Option<&str>) -> Result<()> {
    for (file, text) in FILES {
        let path = dir.join(file);
        let mut text = (*text).to_owned();
        if *file == MANIFEST {
            text = text.replacen(
                &format!("id = \"{EXAMPLE_ID}\""),
                &format!("id = \"{id}\""),
                1,
            );
            if let Some(name) = name {
                let quoted = toml::Value::String(name.to_owned()).to_string();
                text = text.replacen("name = \"Пример: Искра\"", &format!("name = {quoted}"), 1);
            }
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::engine;
    use crate::system::package::Package;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ttrpg-core-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_example_is_clean_and_its_tests_pass() {
        let root = temp("example");
        install_example_if_empty(&root).unwrap();
        let package = Package::load(&root.join(EXAMPLE_ID)).unwrap();
        let (engine, problems) = engine::check(package);
        assert_eq!(problems, vec![]);
        let results = engine.unwrap().run_tests();
        assert_eq!(results.len(), 6);
        for r in &results {
            assert_eq!(r.error, None, "{}: {}", r.file, r.name);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn creates_new_packages_from_the_example() {
        let root = temp("create");
        let dir = create(&root, "my-game", "Моя \"игра\"").unwrap();
        let package = Package::load(&dir).unwrap();
        assert_eq!(package.manifest.id, "my-game");
        assert_eq!(package.manifest.name, "Моя \"игра\"");
        assert_eq!(engine::check(package).1, vec![]);
        assert!(create(&root, "my-game", "x").is_err());
        assert!(create(&root, "My Game", "x").is_err());
        // Not empty any more, so the example is not installed.
        install_example_if_empty(&root).unwrap();
        assert!(!root.join(EXAMPLE_ID).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
