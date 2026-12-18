//! Bakes build information into the binary: git branch, short commit and commit date.
//!
//! Each value comes from an environment variable when set (the Nix flake passes them,
//! because a flake build has no `.git` directory), otherwise from `git` in the source
//! tree. Values that can't be determined are left empty and are simply not shown.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let branch = from_env("MD_SERVE_GIT_BRANCH").or_else(git_branch);
    let rev = from_env("MD_SERVE_GIT_REV").or_else(git_rev);
    let date = from_env("MD_SERVE_GIT_DATE").or_else(|| git(&["log", "-1", "--format=%cs"]));

    println!(
        "cargo:rustc-env=MD_SERVE_GIT_BRANCH={}",
        branch.unwrap_or_default()
    );
    println!(
        "cargo:rustc-env=MD_SERVE_GIT_REV={}",
        rev.unwrap_or_default()
    );
    println!(
        "cargo:rustc-env=MD_SERVE_GIT_DATE={}",
        date.unwrap_or_default()
    );

    for var in [
        "MD_SERVE_GIT_BRANCH",
        "MD_SERVE_GIT_REV",
        "MD_SERVE_GIT_DATE",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    // Re-run when the checked-out commit/branch or the staged files change.
    if let Some(git_dir) = git(&["rev-parse", "--git-dir"]).map(PathBuf::from) {
        for file in ["HEAD", "index"] {
            println!("cargo:rerun-if-changed={}", git_dir.join(file).display());
        }
        if let Some(head_ref) = git(&["symbolic-ref", "-q", "HEAD"]) {
            println!(
                "cargo:rerun-if-changed={}",
                git_dir.join(head_ref).display()
            );
        }
    }
}

fn from_env(var: &str) -> Option<String> {
    std::env::var(var).ok().filter(|v| !v.is_empty())
}

/// Trimmed stdout of a successful git command, `None` if git is missing or fails.
fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

fn git_branch() -> Option<String> {
    // "HEAD" means a detached checkout (e.g. a tag): no branch to show.
    git(&["rev-parse", "--abbrev-ref", "HEAD"]).filter(|b| b != "HEAD")
}

fn git_rev() -> Option<String> {
    let rev = git(&["rev-parse", "--short", "HEAD"])?;
    // Uncommitted changes to tracked files: this build doesn't match the commit.
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some();
    Some(if dirty { format!("{rev}-dirty") } else { rev })
}
