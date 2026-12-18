#[cfg(unix)]
mod daemon;
mod renderer;
mod scanner;
#[cfg(test)]
mod test_util;
mod version;

use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};

use clap::Parser;
use html_escape::{encode_double_quoted_attribute as attr, encode_text as text};
use renderer::{RenderContext, Renderer};
use rust_embed::RustEmbed;
use scanner::{is_markdown, is_mermaid, resolve_within, DocSiteMap};
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

/// How long a directory scan is reused before the tree is rebuilt (picks up new/removed files).
const RESCAN_INTERVAL: Duration = Duration::from_secs(2);

#[derive(RustEmbed)]
#[folder = "assets/"]
struct Asset;

/// Serve a directory of markdown files (with mermaid diagrams) as a browsable site.
#[derive(Parser, Debug)]
#[command(version = version::SUMMARY.as_str(), about)]
struct Args {
    /// Documentation directory (defaults to the current directory)
    dir: Option<PathBuf>,
    /// Address to bind
    #[arg(short = 'H', long, default_value = "127.0.0.1")]
    host: String,
    /// Port to listen on
    #[arg(short, long, default_value_t = 3000)]
    port: u16,
    /// Run in the background (detached from the terminal); stop with --stop
    #[arg(short, long)]
    daemon: bool,
    /// Stop the background server running on --port
    #[arg(short, long, conflicts_with_all = ["daemon", "status"])]
    stop: bool,
    /// Show whether a background server is running on --port
    #[arg(short = 'a', long, conflicts_with = "daemon")]
    status: bool,
    /// Stop all background servers (every port)
    #[arg(short = 'k', long, conflicts_with_all = ["daemon", "stop", "status"])]
    kill_all: bool,
    /// PID file for --daemon/--stop/--status [default: $XDG_RUNTIME_DIR/md-serve/<port>.pid]
    #[arg(short = 'i', long, value_name = "PATH")]
    pid_file: Option<PathBuf>,
    /// Log file for --daemon [default: next to the PID file, <port>.log]
    #[arg(long, value_name = "PATH")]
    log_file: Option<PathBuf>,
    /// Log every request (and the directory scan); errors are always shown
    #[arg(short, long)]
    verbose: bool,
}

/// Set once from --verbose at startup; read by `verbose!`.
static VERBOSE: AtomicBool = AtomicBool::new(false);

/// `println!` that only prints with --verbose.
macro_rules! verbose {
    ($($arg:tt)*) => {
        if VERBOSE.load(Ordering::Relaxed) {
            println!($($arg)*);
        }
    };
}

#[derive(Clone)]
struct AppState {
    /// Canonical docs root; every served file must resolve inside it.
    root: Arc<PathBuf>,
    sitemap: Arc<Mutex<(Instant, Arc<DocSiteMap>)>>,
}

impl AppState {
    /// Current sitemap, rescanning the directory if the cached one is stale.
    fn sitemap(&self) -> Arc<DocSiteMap> {
        let mut cached = self.sitemap.lock().unwrap();
        if cached.0.elapsed() > RESCAN_INTERVAL {
            *cached = (Instant::now(), Arc::new(DocSiteMap::scan(&self.root)));
        }
        cached.1.clone()
    }
}

fn main() {
    let args = Args::parse();
    VERBOSE.store(args.verbose, Ordering::Relaxed);

    #[cfg(unix)]
    let pid_file = args
        .pid_file
        .clone()
        .unwrap_or_else(|| daemon::default_pid_file(args.port));
    #[cfg(unix)]
    let log_file = args
        .log_file
        .clone()
        .unwrap_or_else(|| daemon::log_file_for(&pid_file));

    if args.stop || args.status || args.daemon || args.kill_all {
        #[cfg(not(unix))]
        {
            eprintln!("--daemon, --stop, --status and --kill-all are only supported on Unix");
            std::process::exit(1);
        }
        #[cfg(unix)]
        if args.kill_all {
            std::process::exit(daemon::stop_all());
        } else if args.stop {
            std::process::exit(daemon::stop(&pid_file));
        } else if args.status {
            std::process::exit(daemon::status(&pid_file, &log_file));
        }
    }

    // Validate the directory before detaching, so errors reach the terminal.
    let docs_dir = args
        .dir
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap());
    let root = docs_dir.canonicalize().unwrap_or_else(|e| {
        eprintln!("Cannot open documentation directory {:?}: {}", docs_dir, e);
        std::process::exit(1);
    });

    #[cfg(unix)]
    if args.daemon {
        let mut serve_args: Vec<OsString> = vec![
            root.clone().into(),
            "--host".into(),
            args.host.clone().into(),
            "--port".into(),
            args.port.to_string().into(),
        ];
        if args.verbose {
            serve_args.push("--verbose".into());
        }
        let mut stop_cmd = String::from("md-serve --stop");
        if args.port != 3000 {
            stop_cmd.push_str(&format!(" --port {}", args.port));
        }
        if let Some(p) = &args.pid_file {
            stop_cmd.push_str(&format!(" --pid-file {}", p.display()));
        }
        let url = format!("http://{}:{}", args.host, args.port);
        std::process::exit(daemon::start(
            &serve_args,
            &url,
            &pid_file,
            &log_file,
            &stop_cmd,
        ));
    }

    let runtime = tokio::runtime::Runtime::new().expect("start tokio runtime");
    runtime.block_on(serve(root, &args.host, args.port, args.pid_file));
}

/// Run the HTTP server in the foreground until Ctrl+C / SIGTERM. A `pid_file`
/// (used by --daemon) is written once listening and removed on shutdown.
async fn serve(root: PathBuf, host: &str, port: u16, pid_file: Option<PathBuf>) {
    verbose!("Scanning documentation directory: {:?}", root);
    let app = router(root);

    let addr = format!("{}:{}", host, port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| {
            eprintln!("Cannot bind {}: {}", addr, e);
            std::process::exit(1);
        });

    #[cfg(unix)]
    if let Some(pid_file) = &pid_file {
        if let Some(pid) = daemon::running_pid(pid_file) {
            eprintln!("Another md-serve (pid {pid}) owns {}", pid_file.display());
            std::process::exit(1);
        }
        if let Err(e) = daemon::write_pid_file(pid_file) {
            eprintln!("Cannot write pid file {}: {}", pid_file.display(), e);
            std::process::exit(1);
        }
    }

    println!(
        "md-serve {} started offline at http://{}",
        version::SUMMARY.as_str(),
        addr
    );
    if pid_file.is_none() {
        println!("Press Ctrl+C to stop.");
    }
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await;

    #[cfg(unix)]
    if let Some(pid_file) = &pid_file {
        daemon::remove_pid_file(pid_file);
    }
    if let Err(e) = result {
        eprintln!("Server error: {}", e);
        std::process::exit(1);
    }
    println!("\nServer stopped.");
}

/// The HTTP routes for a docs directory. `root` must be canonical.
fn router(root: PathBuf) -> Router {
    let sitemap = Arc::new(DocSiteMap::scan(&root));
    let state = AppState {
        root: Arc::new(root),
        sitemap: Arc::new(Mutex::new((Instant::now(), sitemap))),
    };
    Router::new()
        .route("/", get(index_handler))
        .route("/{*path}", get(page_handler))
        .route("/assets/{*path}", get(asset_handler))
        // Browsers ask for /favicon.ico on their own; serve the bundled icon.
        .route("/favicon.ico", get(favicon_handler))
        .with_state(state)
}

/// Resolves on Ctrl+C, or on SIGTERM (sent by `md-serve --stop`, systemd, `kill`).
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

fn html_response(body: String) -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], body).into_response()
}

async fn index_handler(State(state): State<AppState>) -> Result<Response, StatusCode> {
    let sitemap = state.sitemap();
    let index = sitemap.index_file.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    let path = state.root.join(index);
    let content = tokio::fs::read_to_string(&path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(html_response(as_html(&state, &sitemap, index, &content)))
}

async fn page_handler(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> Result<Response, StatusCode> {
    // Canonicalize and require the result to stay inside the docs root (blocks `..`,
    // encoded traversal, symlink escapes and hidden files like `.git/config`).
    let target_path = resolve_within(&state.root, &state.root.join(&path)).ok_or_else(|| {
        verbose!("Not found or outside docs root: {}", path);
        StatusCode::NOT_FOUND
    })?;

    if !target_path.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    verbose!("Serving {}", target_path.display());

    let content = tokio::fs::read(&target_path).await.map_err(|e| {
        eprintln!("Unable to read file {}: {}", target_path.display(), e);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let rel_path = target_path
        .strip_prefix(state.root.as_path())
        .unwrap()
        .to_string_lossy()
        .into_owned();

    if is_markdown(&target_path) {
        let sitemap = state.sitemap();
        return Ok(html_response(as_html(
            &state,
            &sitemap,
            &rel_path,
            &String::from_utf8_lossy(&content),
        )));
    }

    if is_mermaid(&target_path) {
        // A linked diagram opened directly: show it as a page of its own.
        let sitemap = state.sitemap();
        let body = format!(
            "<h1>{}</h1>\n{}",
            text(&rel_path),
            Renderer::mermaid_block(&String::from_utf8_lossy(&content))
        );
        return Ok(html_response(page_html(
            &sitemap, &rel_path, &rel_path, &body,
        )));
    }

    // Anything else (images, PDFs, ...) is served raw.
    let mime = infer::get(&content)
        .map(|kind| kind.mime_type().to_string())
        .unwrap_or_else(|| {
            mime_guess::from_path(&target_path)
                .first_or_octet_stream()
                .to_string()
        });
    Ok(([(header::CONTENT_TYPE, mime)], content).into_response())
}

fn as_html(state: &AppState, sitemap: &DocSiteMap, rel_path: &str, content: &str) -> String {
    let full_path = state.root.join(rel_path);
    let current_dir = full_path.parent().unwrap_or(state.root.as_path());
    let ctx = RenderContext {
        root: &state.root,
        current_dir,
    };
    let html_content = Renderer::render_markdown(content, &ctx);

    let current_url = format!("/{}", rel_path);
    let title = sitemap
        .flat_pages
        .iter()
        .find(|(url, _)| url == &current_url)
        .map(|(_, t)| t.clone())
        .unwrap_or_else(|| rel_path.to_string());

    page_html(sitemap, rel_path, &title, &html_content)
}

/// Wrap rendered content in the layout with sidebar and prev/next links.
fn page_html(sitemap: &DocSiteMap, rel_path: &str, title: &str, html_content: &str) -> String {
    let current_url = format!("/{}", rel_path);
    let index_url = sitemap.index_file.as_ref().map(|f| format!("/{}", f));
    let sidebar_html =
        Renderer::render_sidebar_html(&sitemap.tree, &current_url, index_url.as_deref());

    let link = |url: &str, label: String| format!(r#"<a href="{}">{}</a>"#, attr(url), label);
    let mut prev_html = String::new();
    let mut next_html = String::new();

    let pages = &sitemap.flat_pages;
    if let Some(pos) = pages.iter().position(|(url, _)| url == &current_url) {
        if pos > 0 {
            let (url, title) = &pages[pos - 1];
            prev_html = link(url, format!("&larr; {}", text(title)));
        }
        if pos + 1 < pages.len() {
            let (url, title) = &pages[pos + 1];
            next_html = link(url, format!("{} &rarr;", text(title)));
        }
    }

    let nav_buttons = format!("{} {}", prev_html, next_html);
    let page_title = format!("{} · Documentation", title);

    Renderer::render_layout(&page_title, html_content, &sidebar_html, &nav_buttons)
}

async fn favicon_handler() -> impl IntoResponse {
    serve_asset("favicon.ico")
}

async fn asset_handler(Path(path): Path<String>) -> impl IntoResponse {
    serve_asset(&path)
}

fn serve_asset(path: &str) -> Response {
    if let Some(file) = Asset::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use tower::ServiceExt;

    /// A docs tree inside `<tmp>/docs`, with a secret file next to (outside) it.
    fn fixture() -> (TempDir, PathBuf) {
        let dir = TempDir::new();
        dir.write("secret.txt", "TOP SECRET");
        dir.write("docs/README.md", "# Home\n\n![flow](guide/flow.mmd)\n");
        dir.write("docs/guide/intro.md", "# Intro\n\nHello a < b & c\n");
        dir.write("docs/guide/zz-last.md", "# Last\n");
        dir.write("docs/guide/flow.mmd", "graph TD\n  A --> B\n");
        dir.write("docs/.git/config", "[core]");
        dir.write("docs/notes.txt", "plain text");
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        std::fs::write(dir.path().join("docs/pic.png"), png).unwrap();
        let root = dir.path().join("docs");
        (dir, root)
    }

    async fn get(root: &std::path::Path, uri: &str) -> (StatusCode, String, String) {
        let response = router(root.to_path_buf())
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (
            status,
            content_type,
            String::from_utf8_lossy(&body).into_owned(),
        )
    }

    #[tokio::test]
    async fn index_serves_readme_with_linked_diagram() {
        let (_dir, root) = fixture();
        let (status, ct, body) = get(&root, "/").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct.starts_with("text/html"));
        assert!(body.contains("<h1>Home</h1>"), "{body}");
        assert!(body.contains(r#"<div class="mermaid">graph TD"#), "{body}");
        assert!(
            body.contains("<title>Readme · Documentation</title>"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn index_is_404_without_readme() {
        let dir = TempDir::new();
        dir.write("other.md", "x");
        let (status, _, _) = get(dir.path(), "/").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn markdown_page_has_sidebar_active_link_and_prev_next() {
        let (_dir, root) = fixture();
        let (status, _, body) = get(&root, "/guide/intro.md").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("Hello a &lt; b &amp; c"), "{body}");
        assert!(
            body.contains(r#"<a href="/guide/intro.md" class="active">Intro</a>"#),
            "{body}"
        );
        assert!(
            body.contains(r#"<a href="/guide/zz-last.md">Zz Last &rarr;</a>"#),
            "{body}"
        );
        assert!(
            !body.contains(r#"href="/README.md""#),
            "root README hidden from sidebar"
        );
    }

    #[tokio::test]
    async fn mermaid_file_renders_as_its_own_page() {
        let (_dir, root) = fixture();
        let (status, ct, body) = get(&root, "/guide/flow.mmd").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct.starts_with("text/html"));
        assert!(body.contains("<h1>guide/flow.mmd</h1>"), "{body}");
        assert!(body.contains("A --&gt; B"), "{body}");
    }

    #[tokio::test]
    async fn other_files_are_served_raw_with_content_type() {
        let (_dir, root) = fixture();
        let (status, ct, _) = get(&root, "/pic.png").await;
        assert_eq!((status, ct.as_str()), (StatusCode::OK, "image/png"));

        let (status, ct, body) = get(&root, "/notes.txt").await;
        assert_eq!(
            (status, ct.as_str(), body.as_str()),
            (StatusCode::OK, "text/plain", "plain text")
        );
    }

    #[tokio::test]
    async fn path_traversal_and_hidden_files_are_404() {
        let (_dir, root) = fixture();
        for uri in [
            "/../secret.txt",
            "/%2e%2e/secret.txt",
            "/..%2Fsecret.txt",
            "/guide/../../secret.txt",
            "/.git/config",
            "/%2Egit/config",
            "/missing.md",
            "/guide",
        ] {
            let (status, _, body) = get(&root, uri).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
            assert!(
                !body.contains("TOP SECRET") && !body.contains("[core]"),
                "{uri}"
            );
        }
    }

    #[tokio::test]
    async fn embedded_assets_are_served() {
        let (_dir, root) = fixture();
        let (status, ct, _) = get(&root, "/assets/common.css").await;
        assert_eq!((status, ct.as_str()), (StatusCode::OK, "text/css"));
        let (status, ct, _) = get(&root, "/assets/mermaid.min.js").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct.contains("javascript"), "{ct}");
        let (status, _, _) = get(&root, "/assets/nope.js").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn favicon_is_served() {
        let (_dir, root) = fixture();
        let (status, ct, _) = get(&root, "/favicon.ico").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct.contains("icon"), "{ct}");
    }

    #[test]
    fn cli_short_options() {
        let args = Args::try_parse_from([
            "md-serve",
            "docs",
            "-H",
            "0.0.0.0",
            "-p",
            "8080",
            "-d",
            "-i",
            "/tmp/x.pid",
        ])
        .unwrap();
        assert_eq!(args.dir, Some(PathBuf::from("docs")));
        assert_eq!((args.host.as_str(), args.port), ("0.0.0.0", 8080));
        assert!(args.daemon);
        assert_eq!(args.pid_file, Some(PathBuf::from("/tmp/x.pid")));

        assert!(Args::try_parse_from(["md-serve", "-s"]).unwrap().stop);
        assert!(Args::try_parse_from(["md-serve", "-a"]).unwrap().status);
        assert!(Args::try_parse_from(["md-serve", "-k"]).unwrap().kill_all);
        assert!(Args::try_parse_from(["md-serve", "-v"]).unwrap().verbose);
        assert!(
            Args::try_parse_from(["md-serve", "--verbose"])
                .unwrap()
                .verbose
        );

        let defaults = Args::try_parse_from(["md-serve"]).unwrap();
        assert_eq!((defaults.host.as_str(), defaults.port), ("127.0.0.1", 3000));
        assert!(!defaults.verbose);
    }

    #[test]
    fn cli_rejects_conflicting_modes() {
        for argv in [
            ["md-serve", "-d", "-s"],
            ["md-serve", "-s", "-a"],
            ["md-serve", "-k", "-d"],
        ] {
            assert!(Args::try_parse_from(argv).is_err(), "{argv:?}");
        }
        let help = Args::try_parse_from(["md-serve", "-h"]).unwrap_err();
        assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
    }
}
