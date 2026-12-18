# md-serve

A small, offline documentation server. Point it at a directory and it serves every
Markdown file under it as a browsable site, with **Mermaid** diagrams and syntax
highlighting. Everything it needs (CSS, Mermaid.js) is built into the binary.

- Recursively finds `.md` / `.markdown` files and shows them as a file tree in the left panel
- `README.md` (or `index.md`) in the starting directory is the home page
- Mermaid diagrams, either inline (`` ```mermaid ``) or linked from `.mmd` / `.mermaid` files
- Syntax-highlighted code blocks, GitHub-flavoured Markdown (tables, task lists, strikethrough)
- Previous / next page links, and a sidebar that highlights the current page
- Collapsible sidebar and folders; what you collapsed is remembered across pages
- Every page shows the build it was served by (version, branch, commit, commit date)
- New or removed files show up without a restart (the tree is rescanned every couple of seconds)
- Only serves files inside the docs directory; hidden files (such as `.git/`) are never served

## Usage

```sh
md-serve                      # serve the current directory on http://127.0.0.1:3000
md-serve ./docs               # serve another directory
md-serve ./docs --port 8080   # pick a port
md-serve ./docs --host 0.0.0.0  # listen on all interfaces (makes the docs reachable from your network)
```

| Option              | Default                              | Description                              |
|---------------------|--------------------------------------|------------------------------------------|
| `[DIR]`             | current dir                          | Documentation root                       |
| `-H, --host <HOST>` | `127.0.0.1`                          | Address to bind                          |
| `-p, --port <PORT>` | `3000`                               | Port to listen on                        |
| `-d, --daemon`      |                                      | Run in the background                    |
| `-s, --stop`        |                                      | Stop the background server on `--port`   |
| `-a, --status`      |                                      | Is a background server running on `--port`? |
| `-k, --kill-all`    |                                      | Stop all background servers (every port) |
| `-i, --pid-file <PATH>` | `$XDG_RUNTIME_DIR/md-serve/<port>.pid` | PID file used by the three options above |
| `--log-file <PATH>` | `<port>.log` next to the PID file    | Where the background server's output goes |
| `-v, --verbose`     |                                      | Log every request (and the directory scan); errors are always shown |
| `-h, --help`        |                                      | Show help                                |

### Running in the background

```sh
md-serve ./docs --daemon            # detach; prints the URL, pid and log file
md-serve --status                   # exit code 0 = running, 3 = not running
md-serve --stop                     # graceful shutdown (SIGTERM)

md-serve ./api-docs -d -p 4000      # one background server per port
md-serve --stop -p 4000
md-serve -k                         # stop every background server at once
```

The background server keeps running after the terminal is closed. Its output is appended
to the log file. Without `$XDG_RUNTIME_DIR` (e.g. on macOS), PID and log files go to
`$TMPDIR/md-serve-<uid>/`. `--daemon` waits until the server is actually listening, so
errors such as a port already in use are reported straight away.
`-k` finds servers through the PID files in that directory, so it does not touch servers
running in the foreground or ones started with a custom `--pid-file`. Background mode is
available on Linux and macOS.

## Mermaid diagrams

Inline, in a fenced code block:

````markdown
```mermaid
graph LR
  A[Write docs] --> B[md-serve] --> C[Browser]
```
````

Linked from a separate file. Image syntax embeds the diagram in the page, and a normal
link opens the diagram as a page of its own:

```markdown
![Request flow](diagrams/flow.mmd)
[Open the diagram](diagrams/flow.mmd)
```

Relative paths are resolved from the Markdown file's directory; paths starting with `/`
are resolved from the docs root. A missing file shows an "Unable to load diagram" notice.

## How it works

```mermaid
flowchart LR
  B[Browser] -->|GET /| I[index handler]
  B -->|GET /path| P[page handler]
  B -->|GET /assets/...| A[embedded assets]
  I --> R
  P -->|.md| R[Markdown renderer]
  P -->|.mmd| M[diagram page]
  P -->|other| F[raw file: images, PDFs...]
  R --> L[layout + sidebar]
  M --> L
  S[(scanner: file tree, rescanned every 2s)] --> L
```

| File              | Responsibility                                                         |
|-------------------|------------------------------------------------------------------------|
| `src/main.rs`     | CLI, HTTP routes, path safety, page layout and prev/next links         |
| `src/scanner.rs`  | Walks the docs directory and builds the sidebar tree and page order    |
| `src/renderer.rs` | Markdown → HTML, syntax highlighting, Mermaid blocks and linked diagrams |
| `assets/`         | CSS, sidebar toggle script and `mermaid.min.js`, embedded at build time |

## Installation

md-serve is installed only through its Nix flake.

### NixOS / home-manager

```nix
{
  inputs.md-serve.url = "github:judiantara/md-serve";

  # NixOS
  imports = [ inputs.md-serve.nixosModules.default ];
  programs.md-serve.enable = true;

  # or home-manager
  imports = [ inputs.md-serve.homeManagerModules.default ];
  programs.md-serve.enable = true;
}
```

`programs.md-serve.package` overrides the package. The flake also exposes
`packages.<system>.default` and `overlays.default`.

### Without a NixOS / home-manager configuration

```sh
nix profile install github:judiantara/md-serve   # add to your user profile
nix run github:judiantara/md-serve -- ./docs     # or run it without installing
```

Nix caches which commit a `github:` URL points to for up to an hour. Add `--refresh` to
pick up a just-pushed commit (`nix run --refresh …`, `nix profile upgrade --refresh md-serve`).

### Which build am I running?

The footer of every page (and `md-serve --version`) shows the build, e.g.
`md-serve 0.1.1 · main · a1b2c3d · 2026-12-18`: version, git branch, short commit and
commit date. Compare the commit with the latest one on GitHub. `-dirty` means the build
had uncommitted changes. Builds through the Nix flake show no branch, because Nix doesn't
expose the branch name of a flake's source; the commit identifies the build.

From a clone of this repository, `make install` adds md-serve to your Nix profile with
`nix profile add .#md-serve` (and upgrades it when run again); `make uninstall` removes it.
Nix flakes only see files tracked by git, so commit or `git add` your changes first.

## Development

The repo has a [devenv](https://devenv.sh) shell (`devenv shell`, or `direnv allow`) with
the Rust toolchain, `pkg-config` and Oniguruma. Common tasks are in the Makefile; run
`make help` to list them:

| Command                 | What it does                                   |
|-------------------------|------------------------------------------------|
| `make dev DIR=./docs`   | Debug build and serve `./docs`                 |
| `make start DIR=./docs` / `make stop` / `make status` | Release build in the background |
| `make stop-all`         | Stop every background server (`md-serve -k`)   |
| `make run DIR=./docs PORT=8080` | Release build and serve                |
| `make build` / `make release` | Debug / optimized build                  |
| `make lint`             | `cargo fmt --check` + `cargo clippy -- -D warnings` |
| `make fmt`              | Format the code with rustfmt                   |
| `make test`             | `cargo test`                                   |
| `make install` / `make uninstall` | Add to / remove from your Nix profile (flake build) |
| `make nix-build`        | Build the flake package into `./result`        |
| `make nix-check`        | `nix flake check`                              |
| `make clean`            | Remove build artifacts                         |
