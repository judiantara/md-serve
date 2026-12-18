# md-serve — common tasks. Run `make` or `make help` to list targets.

BIN     := md-serve
DIR     ?= .
HOST    ?= 127.0.0.1
PORT    ?= 3000
PREFIX  ?= $(HOME)/.cargo
CARGO   ?= cargo
NIX     ?= nix

.DEFAULT_GOAL := help
.PHONY: help build release run dev start stop stop-all status install uninstall check lint fmt fmt-check test clean \
        nix-build nix-run nix-check nix-lock

help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "}; {printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}'
	@echo
	@echo "  Variables: DIR=$(DIR) HOST=$(HOST) PORT=$(PORT) PREFIX=$(PREFIX)"

build: ## Debug build
	$(CARGO) build

release: ## Optimized build (target/release/md-serve)
	$(CARGO) build --release

run: ## Serve DIR (default: .) on HOST:PORT
	$(CARGO) run --release -- "$(DIR)" --host $(HOST) --port $(PORT)

dev: ## Serve DIR with a debug build (faster to compile)
	$(CARGO) run -- "$(DIR)" --host $(HOST) --port $(PORT)

start: ## Serve DIR in the background (release build)
	$(CARGO) run --release -- "$(DIR)" --host $(HOST) --port $(PORT) --daemon

stop: ## Stop the background server on PORT
	$(CARGO) run --release -- --stop --port $(PORT)

stop-all: ## Stop every background server (all ports)
	$(CARGO) run --release -- --kill-all

status: ## Is a background server running on PORT?
	@$(CARGO) run --release --quiet -- --status --port $(PORT)

install: ## Install md-serve into PREFIX/bin (default ~/.cargo/bin)
	$(CARGO) install --path . --locked --root "$(PREFIX)"

uninstall: ## Remove md-serve from PREFIX/bin
	$(CARGO) uninstall $(BIN) --root "$(PREFIX)"

check: ## Type-check without building
	$(CARGO) check

lint: fmt-check ## Check formatting and run clippy, failing on warnings
	$(CARGO) clippy -- -D warnings

fmt: ## Format the code with rustfmt
	$(CARGO) fmt

fmt-check: ## Fail if code is not rustfmt-formatted
	$(CARGO) fmt --check

test: ## Run tests
	$(CARGO) test

clean: ## Remove build artifacts
	$(CARGO) clean
	rm -f result

nix-build: ## Build the flake package (./result/bin/md-serve)
	$(NIX) build .#default

nix-run: ## Run via the flake: make nix-run DIR=./docs
	$(NIX) run .#default -- "$(DIR)" --host $(HOST) --port $(PORT)

nix-check: ## Evaluate and check the flake
	$(NIX) flake check

nix-lock: ## Update flake.lock (nixpkgs)
	$(NIX) flake update
