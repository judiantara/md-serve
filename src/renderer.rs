use html_escape::{encode_double_quoted_attribute as attr, encode_text as text};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::html::highlighted_html_for_string;
use syntect::parsing::SyntaxSet;

use crate::scanner::{is_mermaid, resolve_within, NavItem};

// Loading syntect's sets is expensive; do it once per process instead of once per request.
static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME: LazyLock<Theme> = LazyLock::new(|| {
    // Any theme available in syntect works, e.g. "base16-ocean.dark", "InspiredGitHub", "Solarized (light)"
    ThemeSet::load_defaults().themes["base16-ocean.dark"].clone()
});

/// Where the markdown being rendered lives; used to resolve linked diagram files.
pub struct RenderContext<'a> {
    /// Canonical docs root.
    pub root: &'a Path,
    /// Directory containing the current markdown file.
    pub current_dir: &'a Path,
}

pub struct Renderer;

impl Renderer {
    pub fn render_markdown(input: &str, ctx: &RenderContext) -> String {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);
        options.insert(Options::ENABLE_GFM);

        let parser = Parser::new_ext(input, options);
        let mut html_output = String::new();
        let mut in_code_block = false;
        let mut code_lang = String::new();
        let mut code_content = String::new();
        // >0 while skipping the alt-text events of an image we replaced with a diagram
        let mut skip_image_depth = 0usize;

        for event in parser {
            if skip_image_depth > 0 {
                match event {
                    Event::Start(Tag::Image { .. }) => skip_image_depth += 1,
                    Event::End(TagEnd::Image) => skip_image_depth -= 1,
                    _ => {}
                }
                continue;
            }

            match event {
                Event::Start(Tag::CodeBlock(kind)) => {
                    in_code_block = true;
                    code_lang = match kind {
                        // Info string may carry extra words, e.g. ```rust ignore
                        CodeBlockKind::Fenced(info) => {
                            info.split_whitespace().next().unwrap_or("").to_string()
                        }
                        CodeBlockKind::Indented => "".to_string(),
                    };
                    code_content.clear();
                }
                Event::End(TagEnd::CodeBlock) => {
                    in_code_block = false;
                    if code_lang.eq_ignore_ascii_case("mermaid") {
                        html_output.push_str(&Self::mermaid_block(&code_content));
                    } else {
                        let ss = &*SYNTAX_SET;
                        // Find syntax or fallback to plaintext
                        let syntax = ss
                            .find_syntax_by_token(&code_lang)
                            .or_else(|| ss.find_syntax_by_extension(&code_lang))
                            .unwrap_or_else(|| ss.find_syntax_plain_text());

                        match highlighted_html_for_string(&code_content, ss, syntax, &THEME) {
                            Ok(highlighted) => html_output.push_str(&highlighted),
                            Err(_) => {
                                html_output.push_str(&format!(
                                    "<pre><code class=\"language-{}\">{}</code></pre>",
                                    attr(&code_lang),
                                    text(&code_content)
                                ));
                            }
                        }
                    }
                }
                Event::Text(t) if in_code_block => {
                    code_content.push_str(&t);
                }
                // ![alt](diagram.mmd) -> inline the linked mermaid file as a diagram
                Event::Start(Tag::Image { ref dest_url, .. })
                    if Self::is_local_mermaid_link(dest_url) =>
                {
                    html_output.push_str(&Self::linked_mermaid(dest_url, ctx));
                    skip_image_depth = 1;
                }
                _ => {
                    let mut buffer = String::new();
                    pulldown_cmark::html::push_html(&mut buffer, std::iter::once(event));
                    html_output.push_str(&buffer);
                }
            }
        }
        html_output
    }

    /// Wrap mermaid source in a div for mermaid.js. The source is HTML-escaped;
    /// mermaid reads `textContent`, so entities are decoded back before parsing.
    pub fn mermaid_block(source: &str) -> String {
        format!("<div class=\"mermaid\">{}</div>", text(source))
    }

    fn strip_query(url: &str) -> &str {
        url.split(['?', '#']).next().unwrap_or(url)
    }

    fn is_local_mermaid_link(url: &str) -> bool {
        let is_external = url.contains("://") || url.starts_with("//") || url.starts_with("data:");
        !is_external && is_mermaid(Path::new(Self::strip_query(url)))
    }

    fn resolve_link(url: &str, ctx: &RenderContext) -> Option<PathBuf> {
        let decoded = percent_encoding::percent_decode_str(Self::strip_query(url))
            .decode_utf8()
            .ok()?;
        let candidate = match decoded.strip_prefix('/') {
            Some(abs) => ctx.root.join(abs), // site-absolute: relative to docs root
            None => ctx.current_dir.join(decoded.as_ref()),
        };
        resolve_within(ctx.root, &candidate)
    }

    fn linked_mermaid(url: &str, ctx: &RenderContext) -> String {
        match Self::resolve_link(url, ctx).and_then(|p| std::fs::read_to_string(p).ok()) {
            Some(source) => Self::mermaid_block(&source),
            None => format!(
                "<div class=\"mermaid-error\">Unable to load diagram <code>{}</code></div>",
                text(url)
            ),
        }
    }

    pub fn render_layout(
        title: &str,
        content: &str,
        sidebar_html: &str,
        prev_next: &str,
    ) -> String {
        let title = text(title);
        let build = text(crate::version::SUMMARY.as_str());
        let build_attr = attr(crate::version::SUMMARY.as_str());
        format!(
            r#"<!DOCTYPE html>
<html lang="en">
  <head>
    <meta charset="UTF-8">
    <meta name="generator" content="md-serve {build_attr}">
    <title>{title}</title>
    <link rel="stylesheet" href="/assets/github-markdown.css">
    <link rel="stylesheet" href="/assets/common.css">
    <link rel="icon" href="/favicon.ico">
    <script src="/assets/mermaid.min.js"></script>
    <script src="/assets/common.js"></script>
  </head>
  <body>
    <button type="button" class="toggle-btn" onclick="toggleSidebar()" aria-label="Toggle sidebar">&larr;</button>
    <nav class="sidebar">
      <h2><a href="/">Documentation</a></h2>
      {sidebar_html}
    </nav>
    <script>restoreTree();</script>
    <main class="main-content markdown-body">
      {content}
      <div class="nav-buttons">
        {prev_next}
      </div>
      <footer class="build-info">md-serve {build}</footer>
    </main>
  </body>
</html>"#
        )
    }

    /// The sidebar file tree as nested lists. Folders are `<details>` (collapsible without
    /// JavaScript; common.js remembers which ones were closed). `current_url` gets the
    /// `active` class and its folders are marked `data-current` so they stay open;
    /// `hidden_url` (the root index page) is omitted.
    pub fn render_sidebar_html(
        items: &[NavItem],
        current_url: &str,
        hidden_url: Option<&str>,
    ) -> String {
        let mut html = String::from(r#"<ul class="nav-tree">"#);
        Self::render_tree_items(&mut html, items, current_url, hidden_url);
        html.push_str("</ul>");
        html
    }

    fn render_tree_items(
        html: &mut String,
        items: &[NavItem],
        current_url: &str,
        hidden_url: Option<&str>,
    ) {
        for item in items {
            if item.is_dir {
                let current = if Self::contains_url(item, current_url) {
                    " data-current"
                } else {
                    ""
                };
                html.push_str(&format!(
                    r#"<li class="nav-dir"><details data-id="{}" open{}><summary>{}</summary><ul>"#,
                    attr(&item.id),
                    current,
                    text(&item.title)
                ));
                Self::render_tree_items(html, &item.children, current_url, hidden_url);
                html.push_str("</ul></details></li>");
            } else if Some(item.url.as_str()) != hidden_url {
                let class = if item.url == current_url {
                    r#" class="active""#
                } else {
                    ""
                };
                html.push_str(&format!(
                    r#"<li class="nav-file"><a href="{}"{}>{}</a></li>"#,
                    attr(&item.url),
                    class,
                    text(&item.title)
                ));
            }
        }
    }

    fn contains_url(item: &NavItem, url: &str) -> bool {
        item.url == url || item.children.iter().any(|c| Self::contains_url(c, url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    /// Render `md` as if it were the file `rel` inside `dir`.
    fn render(dir: &TempDir, rel: &str, md: &str) -> String {
        let file = dir.path().join(rel);
        let ctx = RenderContext {
            root: dir.path(),
            current_dir: file.parent().unwrap(),
        };
        Renderer::render_markdown(md, &ctx)
    }

    fn nav(title: &str, url: &str) -> NavItem {
        NavItem {
            id: format!("nav-{title}"),
            title: title.into(),
            url: url.into(),
            is_dir: false,
            children: vec![],
        }
    }

    #[test]
    fn inline_mermaid_is_html_escaped() {
        let dir = TempDir::new();
        let html = render(
            &dir,
            "a.md",
            "```mermaid\ngraph LR\n  A -->|a<b & c| B\n```\n",
        );
        assert!(html.contains(r#"<div class="mermaid">graph LR"#), "{html}");
        assert!(html.contains("A --&gt;|a&lt;b &amp; c| B"), "{html}");
        assert!(
            !html.contains("<pre"),
            "mermaid must not be syntax-highlighted: {html}"
        );
    }

    #[test]
    fn mermaid_fence_accepts_extra_info_words_and_any_case() {
        let dir = TempDir::new();
        let html = render(&dir, "a.md", "```Mermaid title=\"x\"\ngraph TD\n```\n");
        assert!(html.contains(r#"<div class="mermaid">graph TD"#), "{html}");
    }

    #[test]
    fn code_blocks_are_highlighted_and_escaped() {
        let dir = TempDir::new();
        let html = render(&dir, "a.md", "```rust\nlet x = \"<b>\";\n```\n");
        assert!(html.contains("<pre style="), "{html}");
        assert!(html.contains("&lt;b&gt;"), "{html}");
        assert!(!html.contains("<b>"), "{html}");

        let unknown = render(&dir, "a.md", "```no-such-lang\n<i>\n```\n");
        assert!(unknown.contains("&lt;i&gt;"), "{unknown}");
    }

    #[test]
    fn linked_diagram_relative_to_current_file() {
        let dir = TempDir::new();
        dir.write(
            "guide/diagrams/flow.mmd",
            "graph TD\n  X[<b>bold</b>] --> Y\n",
        );
        let html = render(&dir, "guide/intro.md", "![Flow](diagrams/flow.mmd)\n");

        assert!(html.contains(r#"<div class="mermaid">graph TD"#), "{html}");
        assert!(html.contains("X[&lt;b&gt;bold&lt;/b&gt;]"), "{html}");
        assert!(!html.contains("<img"), "image tag must be replaced: {html}");
        assert!(!html.contains("Flow"), "alt text must not leak: {html}");
    }

    #[test]
    fn linked_diagram_absolute_from_root_and_url_encoded() {
        let dir = TempDir::new();
        dir.write("shared/my flow.mermaid", "graph LR\n");
        let html = render(
            &dir,
            "guide/deep/page.md",
            "![a](/shared/my%20flow.mermaid?v=1#top)\n",
        );
        assert!(html.contains(r#"<div class="mermaid">graph LR"#), "{html}");
    }

    #[test]
    fn missing_or_escaping_diagram_shows_error() {
        let dir = TempDir::new();
        dir.write("secret.mmd", "graph TD\n  secret\n");
        dir.write("docs/readme.md", "x");
        let root = dir.path().join("docs");
        let ctx = RenderContext {
            root: &root,
            current_dir: &root,
        };

        let missing = Renderer::render_markdown("![x](nope.mmd)", &ctx);
        assert!(missing.contains("mermaid-error"), "{missing}");
        assert!(missing.contains("<code>nope.mmd</code>"), "{missing}");

        let escape = Renderer::render_markdown("![x](../secret.mmd)", &ctx);
        assert!(escape.contains("mermaid-error"), "{escape}");
        assert!(
            !escape.contains("secret\n"),
            "must not read outside root: {escape}"
        );
    }

    #[test]
    fn external_and_regular_images_are_left_alone() {
        let dir = TempDir::new();
        let html = render(
            &dir,
            "a.md",
            "![a](https://example.com/x.mmd) ![b](pic.png)\n",
        );
        assert!(
            html.contains(r#"<img src="https://example.com/x.mmd""#),
            "{html}"
        );
        assert!(html.contains(r#"<img src="pic.png""#), "{html}");
        assert!(!html.contains("mermaid"), "{html}");
    }

    #[test]
    fn plain_link_to_diagram_stays_a_link() {
        let dir = TempDir::new();
        let html = render(&dir, "a.md", "[see](flow.mmd)\n");
        assert!(html.contains(r#"<a href="flow.mmd">see</a>"#), "{html}");
    }

    #[test]
    fn content_after_linked_diagram_still_renders() {
        let dir = TempDir::new();
        dir.write("d.mmd", "graph TD\n");
        let html = render(&dir, "a.md", "![*alt*](d.mmd) after **bold**\n");
        assert!(html.contains("after <strong>bold</strong>"), "{html}");
        assert!(!html.contains("<em>alt</em>"), "{html}");
    }

    #[test]
    fn sidebar_marks_active_hides_index_and_escapes() {
        let items = vec![
            NavItem {
                id: "nav-guide".into(),
                title: "Guide <&>".into(),
                url: String::new(),
                is_dir: true,
                children: vec![
                    nav("Intro", "/guide/intro.md"),
                    nav("Other", "/guide/other.md"),
                ],
            },
            nav("Readme", "/README.md"),
        ];
        let html = Renderer::render_sidebar_html(&items, "/guide/intro.md", Some("/README.md"));

        assert!(
            html.contains(r#"<a href="/guide/intro.md" class="active">Intro</a>"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<a href="/guide/other.md">Other</a>"#),
            "{html}"
        );
        assert!(!html.contains("/README.md"), "root index is hidden: {html}");
        assert!(
            html.contains("<summary>Guide &lt;&amp;&gt;</summary>"),
            "{html}"
        );
    }

    #[test]
    fn sidebar_is_well_formed_nested_lists() {
        let items = vec![
            NavItem {
                id: "nav-a".into(),
                title: "A".into(),
                url: String::new(),
                is_dir: true,
                children: vec![NavItem {
                    id: "nav-a-b".into(),
                    title: "B".into(),
                    url: String::new(),
                    is_dir: true,
                    children: vec![nav("Deep", "/a/b/deep.md")],
                }],
            },
            NavItem {
                id: "nav-c".into(),
                title: "C".into(),
                url: String::new(),
                is_dir: true,
                children: vec![nav("Other", "/c/other.md")],
            },
            nav("Top", "/top.md"),
        ];
        let html = Renderer::render_sidebar_html(&items, "/a/b/deep.md", None);

        assert!(html.starts_with(r#"<ul class="nav-tree">"#) && html.ends_with("</ul>"));
        // every list child is an <li>; nothing (inputs, labels) sits directly in a <ul>
        for chunk in html.split("<ul").skip(1) {
            let inner = &chunk[chunk.find('>').unwrap() + 1..];
            assert!(
                inner.starts_with("<li") || inner.starts_with("</ul>"),
                "{inner}"
            );
        }
        assert_eq!(
            html.matches("<details").count(),
            html.matches("</details>").count()
        );
        // folders on the path to the current page are marked, others are not
        assert!(
            html.contains(r#"<details data-id="nav-a" open data-current>"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<details data-id="nav-a-b" open data-current>"#),
            "{html}"
        );
        assert!(html.contains(r#"<details data-id="nav-c" open>"#), "{html}");
        assert!(html.contains(r#"<li class="nav-file"><a href="/top.md">Top</a></li>"#));
    }

    #[test]
    fn layout_escapes_title_and_embeds_parts() {
        let html = Renderer::render_layout("<script>", "BODY", "SIDEBAR", "NAV");
        assert!(html.contains("<title>&lt;script&gt;</title>"), "{html}");
        let footer = format!(
            r#"<footer class="build-info">md-serve {}</footer>"#,
            crate::version::SUMMARY.as_str()
        );
        assert!(html.contains(&footer), "{html}");
        for part in ["BODY", "SIDEBAR", "NAV", "/assets/mermaid.min.js"] {
            assert!(html.contains(part), "missing {part}");
        }
    }
}
