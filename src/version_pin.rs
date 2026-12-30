//! The `version` a workspace asks for: the one ciabatta its workflows run on.
//!
//! Two versions can compile a graph or a cache key differently, so a repo may
//! name the one it is built with, at the top of its root config. A different
//! ciabatta then refuses to run its workflows. Everything that only looks —
//! `--graph`, the web app, `config` — still works, so a mismatch can be seen
//! and fixed with the ciabatta at hand.

use std::path::Path;

use anyhow::{Result, bail};
use serde::Deserialize;

/// The root config, as far as the pin goes. Read by itself, ahead of the rest:
/// a config written for a newer ciabatta may hold things this one can't parse,
/// and "you need 0.13.0" is the useful half of that story.
#[derive(Deserialize)]
struct Pin {
    #[serde(default)]
    version: Option<String>,
}

/// Fail unless this ciabatta is the one the workspace around `start` asks for.
/// A workspace that names no version takes any.
pub fn check(start: &Path) -> Result<()> {
    let Some(root) = crate::workspace::find_workspace_root(start) else {
        return Ok(());
    };
    let Some(path) = crate::config::config_path(&root) else {
        return Ok(());
    };
    let pin: Pin = crate::format::load(&path)?;
    if let Some(wanted) = pin.version
        && let Some(message) = mismatch(&wanted, env!("CARGO_PKG_VERSION"), &path)
    {
        bail!(message);
    }
    Ok(())
}

/// What to say when `ours` isn't the `wanted` version, or `None` when it is.
fn mismatch(wanted: &str, ours: &str, path: &Path) -> Option<String> {
    let wanted = wanted.trim();
    let wanted = wanted.strip_prefix('v').unwrap_or(wanted);
    if wanted.is_empty() || wanted == ours {
        return None;
    }
    let install = if cfg!(windows) {
        format!(
            "& ([scriptblock]::Create((irm https://forsyth-creations.github.io/Ciabatta/install.ps1))) -Version {wanted}"
        )
    } else {
        format!(
            "curl -fsSL https://forsyth-creations.github.io/Ciabatta/install.sh | sh -s -- --version {wanted}"
        )
    };
    Some(format!(
        "This workspace runs on ciabatta {wanted}, and this is {ours}, so nothing was run.\n\
         Install {wanted}:\n  {install}\n\
         Or change `version` in {}.",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = env!("CARGO_PKG_VERSION");

    /// A checkout with `config` at its root, removed when dropped.
    struct Checkout(std::path::PathBuf);

    impl Checkout {
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Checkout {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn workspace(config: &str) -> Checkout {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ciabatta-version-pin-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::create_dir_all(dir.join(".ciabatta")).unwrap();
        std::fs::write(dir.join(".ciabatta/ciabatta.yaml"), config).unwrap();
        Checkout(dir)
    }

    #[test]
    fn no_version_or_the_running_one_is_fine() {
        for config in [
            "workspace:\n  name: repo\n".to_string(),
            format!("version: {OURS}\n"),
            format!("version: v{OURS}\n"),
        ] {
            check(workspace(&config).path()).expect(&config);
        }
    }

    #[test]
    fn another_version_is_refused_and_says_how_to_get_it() {
        let dir = workspace("version: 0.0.1\n");
        let err = check(dir.path()).unwrap_err().to_string();
        assert!(err.contains("ciabatta 0.0.1"), "{err}");
        assert!(err.contains(OURS), "{err}");
        assert!(err.contains("ersion 0.0.1"), "the install command: {err}");
    }

    /// The root decides, from anywhere inside; a package's own `version` is
    /// not a pin.
    #[test]
    fn only_the_root_config_pins() {
        let dir = workspace("version: 0.0.1\n");
        let package = dir.path().join("packages/api");
        std::fs::create_dir_all(package.join(".ciabatta")).unwrap();
        let own = package.join(".ciabatta/ciabatta.yaml");
        std::fs::write(&own, format!("version: {OURS}\n")).unwrap();
        assert!(check(&package).is_err());

        let dir = workspace("workspace:\n  name: repo\n");
        let package = dir.path().join("packages/api");
        std::fs::create_dir_all(package.join(".ciabatta")).unwrap();
        std::fs::write(package.join(".ciabatta/ciabatta.yaml"), "version: 0.0.1\n").unwrap();
        check(&package).unwrap();
    }

    /// The rest of the file may be written for a ciabatta this one isn't.
    #[test]
    fn the_pin_is_read_even_when_the_rest_does_not_parse() {
        let dir = workspace("version: 0.0.1\nworkflows: [not, a, map]\n");
        let err = check(dir.path()).unwrap_err().to_string();
        assert!(err.contains("ciabatta 0.0.1"), "{err}");
    }
}
