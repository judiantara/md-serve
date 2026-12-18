//! Build information baked in by build.rs (see there for where each value comes from).

use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_BRANCH: &str = env!("MD_SERVE_GIT_BRANCH");
pub const GIT_REV: &str = env!("MD_SERVE_GIT_REV");
pub const GIT_DATE: &str = env!("MD_SERVE_GIT_DATE");

/// "0.1.0 · main · a1b2c3d · 2026-12-18"; unknown parts are left out.
pub static SUMMARY: LazyLock<String> =
    LazyLock::new(|| summary(VERSION, GIT_BRANCH, GIT_REV, GIT_DATE));

pub fn summary(version: &str, branch: &str, rev: &str, date: &str) -> String {
    [version, branch, rev, date]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_skips_unknown_parts() {
        assert_eq!(
            summary("0.1.0", "main", "a1b2c3d", "2026-12-18"),
            "0.1.0 · main · a1b2c3d · 2026-12-18"
        );
        assert_eq!(
            summary("0.1.0", "", "a1b2c3d-dirty", ""),
            "0.1.0 · a1b2c3d-dirty"
        );
        assert_eq!(summary("0.1.0", "", "", ""), "0.1.0");
    }

    #[test]
    fn baked_in_version_matches_cargo_toml() {
        assert!(SUMMARY.starts_with(VERSION));
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
    }
}
