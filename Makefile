# md-serve — common tasks. Run `make` or `make help` to list targets.
MAKEFLAGS += --always-make --no-print-directory --silent

DIR     ?= .
HOST    ?= 127.0.0.1
PORT    ?= 3000
CARGO   ?= cargo
NIX     ?= nix

.DEFAULT_GOAL := help

.ONESHELL: $(MAKECMDGOALS)

help: ## Show this help
	grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*## "}; {printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}'
	echo
	echo "  Variables: DIR=$(DIR) HOST=$(HOST) PORT=$(PORT)"

build: ## Debug build
	$(CARGO) build

release: clean lint check ## Optimized build (target/release/md-serve)
	$(CARGO) build --release

run: ## Serve DIR (default: .) on HOST:PORT
	$(CARGO) run --release -- "$(DIR)" --host $(HOST) --port $(PORT)

dev: ## Serve DIR with a debug build (faster to compile), logging every request
	$(CARGO) run -- "$(DIR)" --host $(HOST) --port $(PORT) --verbose

start: ## Serve DIR in the background (release build)
	$(CARGO) run --release -- "$(DIR)" --host $(HOST) --port $(PORT) --daemon

stop: ## Stop the background server on PORT
	$(CARGO) run --release -- --stop --port $(PORT)

stop-all: ## Stop every background server (all ports)
	$(CARGO) run --release -- --kill-all

status: ## Is a background server running on PORT?
	$(CARGO) run --release --quiet -- --status --port $(PORT) || true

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

install: ## Install md-serve from this repo into your Nix profile (re-run to upgrade)
	# `.#md-serve` (not `.`) so the profile entry is named md-serve, not after this directory
	if $(NIX) profile list --json | grep -q '"md-serve":'; then \
		$(NIX) profile upgrade md-serve; \
	else \
		$(NIX) profile add .#md-serve; \
	fi

uninstall: ## Remove md-serve from your Nix profile
	$(NIX) profile remove md-serve

nix-build: ## Build the flake package (./result/bin/md-serve)
	$(NIX) build .#default

nix-run: ## Run via the flake: make nix-run DIR=./docs
	$(NIX) run .#default -- "$(DIR)" --host $(HOST) --port $(PORT)

nix-check: ## Evaluate and check the flake
	$(NIX) flake check

nix-lock: ## Update flake.lock (nixpkgs)
	$(NIX) flake update
