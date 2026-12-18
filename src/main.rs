mod scanner;
mod renderer;

use axum::{
    extract::{Path, State},
    http::{header, StatusCode, HeaderMap},
    response::{IntoResponse},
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

async fn index_handler(State(state): State<AppState>) -> Result<impl IntoResponse, StatusCode> {
    // Check for README.md or index.md in root
    for candidate in &["README.md", "index.md", "Readme.md"] {
        let candidate_path = state.sitemap.root_path.join(candidate);
        if candidate_path.exists() {
            if let Ok(content) = tokio::fs::read_to_string(candidate_path).await {
                let mut headers = HeaderMap::new();
                headers.insert(header::CONTENT_TYPE, "text/html; charset=utf-8".parse().unwrap());
                return Ok((headers, as_html(&state, candidate, &content).into_bytes()));
            }
        }
    }

    // // Fallback if no index file exists: redirect to first available markdown page
    // if let Some((first_url, _)) = state.sitemap.flat_pages.first() {
    //     return Ok(axum::response::Redirect::to(first_url).into_response());
    // }

    Err(StatusCode::NOT_FOUND)
}

async fn page_handler(State(state): State<AppState>, Path(path): Path<String>) -> Result<impl IntoResponse, StatusCode> {
    let target_path = state.sitemap.root_path.join(&path);

    println!("Serving {}", target_path.display());

    if target_path.exists() && target_path.is_file() {
        if let Ok(content) = tokio::fs::read(&target_path).await {
            let mut headers = HeaderMap::new();
            if let Some(kind) = infer::get(&content) {
                if kind.mime_type().starts_with("image/") {
                    headers.insert(header::CONTENT_TYPE, kind.mime_type().parse().unwrap());
                    return Ok((headers, content));
                }

                headers.insert(header::CONTENT_TYPE, "application/octet-stream".parse().unwrap());
                return Ok((headers, content));
            }

            if is_markdown(&target_path) {
                headers.insert(header::CONTENT_TYPE, "text/html; charset=utf-8".parse().unwrap());
                return Ok((headers, as_html(&state, &path.to_string(), &String::from_utf8_lossy(&content)).into_bytes()));
            }

            println!("File kind unknown");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        println!("unable read File {}", target_path.display());
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    println!("File not found");
    Err(StatusCode::NOT_FOUND)
}

fn is_markdown(path: &PathBuf) -> bool {
    path
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or(false, |ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn as_html(state: &AppState, rel_path: &str, content: &str) -> String {
    let html_content = Renderer::render_markdown(content);
    let sidebar_html = Renderer::render_sidebar_html(&state.sitemap.tree);

    // Compute Prev / Next Links
    let current_url = format!("/{}", PathBuf::from(rel_path).to_string_lossy());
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

    Renderer::render_layout("Documentation", &html_content, &sidebar_html, &nav_buttons)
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
