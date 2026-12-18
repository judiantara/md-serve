use pulldown_cmark::{Parser, Event, Tag, TagEnd, CodeBlockKind, Options};
use syntect::parsing::SyntaxSet;
use syntect::highlighting::{ThemeSet};
use syntect::html::highlighted_html_for_string;

pub struct Renderer;

impl Renderer {
    pub fn render_markdown(input: &str) -> String {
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

        // Initialize syntect sets (compiled statically into binary)
        let ss = SyntaxSet::load_defaults_newlines();
        let ts = ThemeSet::load_defaults();
        // You can pick any theme available in syntect, e.g., "base16-ocean.dark", "inspired-github", "solarized-light"
        let theme = &ts.themes["base16-ocean.dark"];

        for event in parser {
            match event {
                Event::Start(Tag::CodeBlock(kind)) => {
                    in_code_block = true;
                    code_lang = match kind {
                        CodeBlockKind::Fenced(lang) => lang.to_string(),
                        CodeBlockKind::Indented => "".to_string(),
                    };
                    code_content.clear();
                }
                Event::End(TagEnd::CodeBlock) => {
                    in_code_block = false;
                    if code_lang == "mermaid" {
                        html_output.push_str(&format!("<div class=\"mermaid\">{}</div>", code_content));
                    } else {
                        // Find syntax or fallback to plaintext
                        let syntax = ss.find_syntax_by_token(&code_lang)
                        .or_else(|| ss.find_syntax_by_extension(&code_lang))
                        .unwrap_or_else(|| ss.find_syntax_plain_text());

                        // Generate highlighted HTML strings with syntect
                        match highlighted_html_for_string(&code_content, &ss, syntax, theme) {
                            Ok(highlighted) => html_output.push_str(&highlighted),
                            Err(_) => {
                                let escaped = html_escape::encode_text(&code_content);
                                html_output.push_str(&format!("<pre><code class=\"language-{}\">{}</code></pre>", code_lang, escaped));
                            }
                        }
                    }
                }
                Event::Text(text) if in_code_block => {
                    code_content.push_str(&text);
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

    pub fn render_layout(title: &str, content: &str, sidebar_html: &str, prev_next: &str) -> String {
        format!(
    r#"<!DOCTYPE html>
    <html lang="en">
    <head>
    <meta charset="UTF-8">
    <title>{}</title>
    <link rel="stylesheet" href="/assets/github-markdown.css">
    <link rel="stylesheet" href="/assets/common.css">
    <script src="/assets/mermaid.min.js"></script>
    <script src="/assets/common.js"></script>
    </head>
    <body>
    <button class="toggle-btn" onclick="toggleSidebar()">&larr;</button>
    <nav class="sidebar">
    <h2>Documentation</h2>
    {}
    </nav>
    <main class="main-content markdown-body">
    {}
    <div class="nav-buttons">
    {}
    </div>
    </main>
    </body>
    </html>"#,
        title, sidebar_html, content, prev_next)
    }

    pub fn render_sidebar_html(items: &[crate::scanner::NavItem]) -> String {
        let mut html = String::from("");
        for item in items {
            if item.is_dir {
                html.push_str(&format!(r#"<input type="checkbox" id="{}" checked><label for="{}">{}</label><ul>"#, item.id, item.id, item.title));
                html.push_str(&Self::render_sidebar_html(&item.children));
                html.push_str("</ul>");
            } else {
                if item.title != "README" {
                    html.push_str(&format!(r#"<li><a href="{}">{}</a></li>"#, item.url, item.title));
                }
            }
        }
        html
    }
}
