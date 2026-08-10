mod scanner;
mod renderer;

use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};

use rust_embed::RustEmbed;
use scanner::DocSiteMap;
use renderer::Renderer;
use std::{path::PathBuf, sync::Arc};

#[derive(RustEmbed)]
#[folder = "assets/"]
struct Asset;

#[derive(Clone)]
struct AppState {
    sitemap: Arc<DocSiteMap>,
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let docs_dir = if args.len() > 1 {
        PathBuf::from(&args[1])
    } else {
        std::env::current_dir().unwrap()
    };

    println!("Scanning documentation directory: {:?}", docs_dir);
    let sitemap = Arc::new(DocSiteMap::scan(&docs_dir));

    let state = AppState { sitemap };

    let app = Router::new()
    .route("/", get(index_handler))
    .route("/*path", get(page_handler))
    .route("/assets/*path", get(asset_handler))
    .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await.unwrap();
    println!("Server started offline at http://127.0.0.1:3000");
    println!("Press Ctrl+C to stop.");
    axum::serve(listener, app).await.unwrap();
}

async fn index_handler(State(state): State<AppState>) -> Response {
    // Check for README.md or index.md in root
    for candidate in &["README.md", "index.md", "Readme.md"] {
        let candidate_path = state.sitemap.root_path.join(candidate);
        if candidate_path.exists() {
            if let Ok(content) = tokio::fs::read_to_string(candidate_path).await {
                return serve_page_content(&state, candidate, &content).await;
            }
        }
    }

    // Fallback if no index file exists: redirect to first available markdown page
    if let Some((first_url, _)) = state.sitemap.flat_pages.first() {
        return axum::response::Redirect::to(first_url).into_response();
    }

    Html("<h1>No Markdown files found in this directory.</h1>".to_string()).into_response()
}

async fn page_handler(State(state): State<AppState>, Path(path): Path<String>) -> Response {
    // 1. Check if the path is requesting an image directly (e.g., .jpg, .png)
    let target_path = state.sitemap.root_path.join(&path);

    if target_path.exists() && target_path.is_file() {
        if let Some(ext) = target_path.extension().and_then(|e| e.to_str()) {
            let ext_lower = ext.to_lowercase();
            if ext_lower == "jpg" || ext_lower == "png" {
                // Read and serve binary image data with appropriate Content-Type
                return match tokio::fs::read(&target_path).await {
                    Ok(bytes) => {
                        let content_type = if ext_lower == "png" {
                            "image/png"
                        } else {
                            "image/jpeg"
                        };

                        ([(header::CONTENT_TYPE, content_type)], bytes).into_response()
                    }
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                };
            }
        }
    }

    // 2. Fallback logic for Markdown / HTML pages
    let rel_md_path = path.strip_suffix(".html").unwrap_or(&path).to_string() + ".md";
    let md_target_path = state.sitemap.root_path.join(&rel_md_path);

    if !md_target_path.exists() {
        return StatusCode::NOT_FOUND.into_response();
    }

    match tokio::fs::read_to_string(&md_target_path).await {
        Ok(content) => serve_page_content(&state, &rel_md_path, &content.replace(".md", ".html")).await,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn serve_page_content(state: &AppState, rel_path: &str, content: &str) -> Response {
    let html_content = Renderer::render_markdown(content);
    let sidebar_html = Renderer::render_sidebar_html(&state.sitemap.tree);

    // Compute Prev / Next Links
    let current_url = format!("/{}", PathBuf::from(rel_path).with_extension("html").to_string_lossy());
    let mut prev_html = String::new();
    let mut next_html = String::new();

    let pages = &state.sitemap.flat_pages;
    if let Some(pos) = pages.iter().position(|(url, _)| url == &current_url) {
        if pos > 0 {
            let (prev_url, prev_title) = &pages[pos - 1];
            prev_html = format!(r#"<a href="{}">&larr; {}</a>"#, prev_url, prev_title);
        }
        if pos + 1 < pages.len() {
            let (next_url, next_title) = &pages[pos + 1];
            next_html = format!(r#"<a href="{}">{} &rarr;</a>"#, next_url, next_title);
        }
    }

    let nav_buttons = format!("{} {}", prev_html, next_html);
    let final_html = Renderer::render_layout("Documentation", &html_content, &sidebar_html, &nav_buttons);

    Html(final_html).into_response()
}

async fn asset_handler(Path(path): Path<String>) -> impl IntoResponse {
    if let Some(file) = Asset::get(&path) {
        let mime = mime_guess::from_path(&path).first_or_octet_stream();
        (
            StatusCode::OK,
         [(header::CONTENT_TYPE, mime.as_ref().to_string())],
         file.data,
        )
        .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}
