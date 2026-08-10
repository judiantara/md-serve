use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct NavItem {
    pub title: String,
    pub url: String,
    pub is_dir: bool,
    pub children: Vec<NavItem>,
}

pub struct DocSiteMap {
    pub tree: Vec<NavItem>,
    pub flat_pages: Vec<(String, String)>, // (url, title)
    pub root_path: PathBuf,
}

impl DocSiteMap {
    pub fn scan<P: AsRef<Path>>(root: P) -> Self {
        let root_path = root.as_ref().to_path_buf();
        let mut flat_pages = Vec::new();
        let tree = Self::build_tree(&root_path, &root_path, &mut flat_pages);

        Self {
            tree,
            flat_pages,
            root_path,
        }
    }

    fn build_tree(current: &Path, root: &Path, flat_pages: &mut Vec<(String, String)>) -> Vec<NavItem> {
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
            b_dir.cmp(&a_dir).then_with(|| a.file_name().cmp(b.file_name()))
        });

        for entry in entries {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy();

            if file_name.starts_with('.') {
                continue; // Skip hidden files/folders
            }

            if path.is_dir() {
                // Recursively build children for this subdirectory first
                let children = Self::build_tree(path, root, flat_pages);

                // Only include the directory if its recursive child tree contains valid files
                if !children.is_empty() {
                    items.push(NavItem {
                        title: file_name.to_string(),
                               url: "".to_string(),
                               is_dir: true,
                               children,
                    });
                }
            } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                let ext_lower = ext.to_lowercase();

                // Only collect specified extensions, completely ignore things like .sh
                if ext_lower == "md" || ext_lower == "jpg" || ext_lower == "png" {
                    let rel_path = path.strip_prefix(root).unwrap();

                    let (url, title) = if ext_lower == "md" {
                        let url = format!("/{}", rel_path.with_extension("html").to_string_lossy());
                        let title = file_name.trim_end_matches(".md").to_string();
                        (url, title)
                    } else {
                        let url = format!("/{}", rel_path.to_string_lossy());
                        let title = file_name.to_string();
                        (url, title)
                    };

                    if ext_lower == "md" {
                        flat_pages.push((url.clone(), title.clone()));
                    }

                    items.push(NavItem {
                        title,
                        url,
                        is_dir: false,
                        children: vec![],
                    });
                }
            }
        }
        items
    }
}
