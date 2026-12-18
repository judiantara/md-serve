use heck::ToTitleCase;
use regex::Regex;
use serde::Serialize;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use walkdir::WalkDir;

#[derive(Serialize, Clone, Debug)]
pub struct NavItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub is_dir: bool,
    pub children: Vec<NavItem>,
}

pub struct DocSiteMap {
    pub tree: Vec<NavItem>,
    pub flat_pages: Vec<(String, String)>, // (url, title)
    /// Path (relative to root) of the README/index file served at `/`, if any.
    pub index_file: Option<String>,
}

// Initialize the regex lazily as a static item
static TITLE_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[_.\-]+").unwrap());

static ID_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^A-Za-z0-9]+").unwrap());

/// Files (case-insensitive) that are served as the default page, in priority order.
const INDEX_CANDIDATES: &[&str] = &["readme.md", "readme.markdown", "index.md", "index.markdown"];

pub fn is_markdown(path: &Path) -> bool {
    has_extension(path, &["md", "markdown"])
}

pub fn is_mermaid(path: &Path) -> bool {
    has_extension(path, &["mmd", "mermaid"])
}

fn has_extension(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| exts.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Resolve `candidate` and make sure it stays inside `root` (which must already be canonical).
/// Rejects `..` escapes, symlinks pointing outside root, and hidden path components.
pub fn resolve_within(root: &Path, candidate: &Path) -> Option<PathBuf> {
    let canon = candidate.canonicalize().ok()?;
    let rel = canon.strip_prefix(root).ok()?;
    let hidden = rel.components().any(|c| match c {
        Component::Normal(name) => name.to_string_lossy().starts_with('.'),
        _ => true,
    });
    if hidden {
        return None;
    }
    Some(canon)
}

impl DocSiteMap {
    pub fn scan(root: &Path) -> Self {
        let mut flat_pages = Vec::new();
        let tree = Self::build_tree(root, root, &mut flat_pages);
        let index_file = Self::find_index(root);

        Self {
            tree,
            flat_pages,
            index_file,
        }
    }

    fn find_index(root: &Path) -> Option<String> {
        let names: Vec<String> = std::fs::read_dir(root)
            .ok()?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();

        INDEX_CANDIDATES.iter().find_map(|candidate| {
            names
                .iter()
                .find(|n| n.eq_ignore_ascii_case(candidate))
                .cloned()
        })
    }

    fn build_tree(
        current: &Path,
        root: &Path,
        flat_pages: &mut Vec<(String, String)>,
    ) -> Vec<NavItem> {
        let mut items = Vec::new();
        let mut entries: Vec<_> = WalkDir::new(current)
            .min_depth(1)
            .max_depth(1)
            .into_iter()
            .filter_map(|e| e.ok())
            .collect();

        // Sort directories first, then files
        entries.sort_by(|a, b| {
            let a_dir = a.file_type().is_dir();
            let b_dir = b.file_type().is_dir();
            b_dir
                .cmp(&a_dir)
                .then_with(|| a.file_name().cmp(b.file_name()))
        });

        for entry in entries {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy();

            if file_name.starts_with('.') {
                continue; // Skip hidden files/folders
            }

            let rel_path = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();

            if path.is_dir() {
                // Recursively build children for this subdirectory first
                let children = Self::build_tree(path, root, flat_pages);

                // Only include the directory if its recursive child tree contains valid files
                if !children.is_empty() {
                    items.push(NavItem {
                        id: Self::make_id(&rel_path),
                        title: Self::title_case(&file_name),
                        url: "".to_string(),
                        is_dir: true,
                        children,
                    });
                }
            } else if is_markdown(path) {
                let url = format!("/{}", rel_path);
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let title = Self::title_case(&stem);
                flat_pages.push((url.clone(), title.clone()));

                items.push(NavItem {
                    id: Self::make_id(&rel_path),
                    title,
                    url,
                    is_dir: false,
                    children: vec![],
                });
            }
        }
        items
    }

    /// Deterministic DOM id derived from the relative path, so it is stable across rescans.
    fn make_id(rel_path: &str) -> String {
        format!("nav-{}", ID_REGEX.replace_all(rel_path, "-"))
    }

    pub fn title_case(title: &str) -> String {
        TITLE_REGEX
            .replace_all(title, " ")
            .to_string()
            .to_title_case()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    fn titles(items: &[NavItem]) -> Vec<&str> {
        items.iter().map(|i| i.title.as_str()).collect()
    }

    #[test]
    fn detects_markdown_and_mermaid_case_insensitively() {
        assert!(is_markdown(Path::new("a/b.md")));
        assert!(is_markdown(Path::new("NOTES.MD")));
        assert!(is_markdown(Path::new("x.markdown")));
        assert!(!is_markdown(Path::new("x.mdx")));
        assert!(!is_markdown(Path::new("md")));

        assert!(is_mermaid(Path::new("flow.mmd")));
        assert!(is_mermaid(Path::new("flow.Mermaid")));
        assert!(!is_mermaid(Path::new("flow.md")));
    }

    #[test]
    fn title_case_splits_separators() {
        assert_eq!(DocSiteMap::title_case("getting-started"), "Getting Started");
        assert_eq!(DocSiteMap::title_case("api_v2.notes"), "Api V2 Notes");
        assert_eq!(DocSiteMap::title_case("README"), "Readme");
    }

    #[test]
    fn ids_are_deterministic_and_html_safe() {
        assert_eq!(
            DocSiteMap::make_id("guide/My Docs.md"),
            "nav-guide-My-Docs-md"
        );
        assert_eq!(
            DocSiteMap::make_id("a/b.md"),
            DocSiteMap::make_id("a/b.md"),
            "same path must give the same id across rescans"
        );
    }

    #[test]
    fn resolve_within_accepts_files_inside_root() {
        let dir = TempDir::new();
        let file = dir.write("guide/intro.md", "# Intro");
        let root = dir.path();

        assert_eq!(
            resolve_within(root, &root.join("guide/intro.md")),
            Some(file.clone())
        );
        // `..` that stays inside the root is fine
        assert_eq!(
            resolve_within(root, &root.join("guide/../guide/intro.md")),
            Some(file)
        );
    }

    #[test]
    fn resolve_within_rejects_escapes_hidden_and_missing() {
        let dir = TempDir::new();
        dir.write("docs/readme.md", "x");
        dir.write("secret.txt", "outside the docs root");
        dir.write("docs/.git/config", "hidden");
        let root = dir.path().join("docs");

        assert_eq!(resolve_within(&root, &root.join("../secret.txt")), None);
        assert_eq!(resolve_within(&root, &root.join(".git/config")), None);
        assert_eq!(resolve_within(&root, &root.join("missing.md")), None);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_within_rejects_symlinks_pointing_outside() {
        let dir = TempDir::new();
        let outside = dir.write("secret.txt", "outside");
        dir.write("docs/readme.md", "x");
        let root = dir.path().join("docs");
        std::os::unix::fs::symlink(&outside, root.join("link.txt")).unwrap();

        assert_eq!(resolve_within(&root, &root.join("link.txt")), None);
    }

    #[test]
    fn scan_builds_tree_dirs_first_and_skips_hidden_and_empty() {
        let dir = TempDir::new();
        dir.write("zeta.md", "z");
        dir.write("alpha.markdown", "a");
        dir.write("notes.txt", "not markdown");
        dir.write("guide/intro.md", "i");
        dir.write("guide/deep/more.md", "m");
        dir.write("empty/image.png", "no markdown here");
        dir.write(".hidden/secret.md", "h");

        let map = DocSiteMap::scan(dir.path());

        assert_eq!(titles(&map.tree), ["Guide", "Alpha", "Zeta"]);
        let guide = &map.tree[0];
        assert!(guide.is_dir);
        assert_eq!(titles(&guide.children), ["Deep", "Intro"]);
        assert_eq!(guide.children[1].url, "/guide/intro.md");

        let urls: Vec<&str> = map.flat_pages.iter().map(|(u, _)| u.as_str()).collect();
        assert_eq!(
            urls,
            [
                "/guide/deep/more.md",
                "/guide/intro.md",
                "/alpha.markdown",
                "/zeta.md"
            ]
        );
    }

    #[test]
    fn index_file_is_found_case_insensitively_readme_first() {
        let dir = TempDir::new();
        assert_eq!(DocSiteMap::scan(dir.path()).index_file, None);

        dir.write("index.md", "i");
        assert_eq!(
            DocSiteMap::scan(dir.path()).index_file.as_deref(),
            Some("index.md")
        );

        dir.write("ReadMe.md", "r");
        assert_eq!(
            DocSiteMap::scan(dir.path()).index_file.as_deref(),
            Some("ReadMe.md")
        );
    }

    #[test]
    fn nested_readme_is_not_an_index() {
        let dir = TempDir::new();
        dir.write("guide/README.md", "nested");
        assert_eq!(DocSiteMap::scan(dir.path()).index_file, None);
    }
}
