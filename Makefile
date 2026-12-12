# Tracersaurus: build, run, release and verify backend and frontend.
# Run `make help` for the list of targets.

BACKEND  := backend
FRONTEND := frontend
BIND     ?= 127.0.0.1:8080

# need(tool, hint): fail with a clear message when a required tool is missing.
define need
@command -v $(1) >/dev/null 2>&1 || { echo "error: '$(1)' is required but not found. $(2)"; exit 1; }
endef

.DEFAULT_GOAL := help
.PHONY: help check-tools check-backend-tools check-frontend-tools check-verify-tools install build build-backend build-frontend release release-backend release-frontend \
        run run-backend run-frontend dev dev-backend dev-frontend debug debug-backend debug-frontend \
        verify verify-backend verify-frontend clean

help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-18s %s\n", $$1, $$2}'

check-backend-tools:
	$(call need,cargo,Install Rust with rustup: https://rustup.rs)
	$(call need,rustc,Install Rust with rustup: https://rustup.rs)

check-frontend-tools:
	$(call need,node,Install Node.js 20.19+ / 22.12+ / 24+: https://nodejs.org)
	$(call need,npm,npm ships with Node.js: https://nodejs.org)
	@test -d $(FRONTEND)/node_modules || { echo "error: frontend dependencies missing. Run 'make install'."; exit 1; }

check-verify-tools:
	$(call need,cargo-deny,Install with: cargo install cargo-deny --locked)

check-tools: check-backend-tools check-frontend-tools check-verify-tools ## Check that required tools are installed
	@echo "cargo:      $$(cargo --version)"
	@echo "rustc:      $$(rustc --version)"
	@echo "cargo-deny: $$(cargo-deny --version)"
	@echo "node:       $$(node --version)"
	@echo "npm:        $$(npm --version)"

install: ## Install frontend dependencies (npm ci)
	$(call need,node,Install Node.js 20.19+ / 22.12+ / 24+: https://nodejs.org)
	$(call need,npm,npm ships with Node.js: https://nodejs.org)
	cd $(FRONTEND) && npm ci

# ---- build (development profile) -------------------------------------------

build: build-backend build-frontend ## Build backend and frontend (development)

build-backend: check-backend-tools ## Build the backend (debug profile)
	cd $(BACKEND) && cargo build

build-frontend: check-frontend-tools ## Build the frontend (development configuration)
	cd $(FRONTEND) && npx ng build --configuration development

# ---- release (optimized artifacts) -----------------------------------------

release: release-backend release-frontend ## Optimized builds: backend/target/release, frontend/dist

release-backend: check-backend-tools ## Build the optimized backend binary
	cd $(BACKEND) && cargo build --release --locked

release-frontend: check-frontend-tools ## Build the optimized frontend bundle
	cd $(FRONTEND) && npx ng build --configuration production && node --test tests/self-hosted-assets.test.mjs

# ---- run (optimized, no watch) ---------------------------------------------

run: ## Run backend and frontend dev servers together (alias for dev)
	@$(MAKE) dev

run-backend: check-backend-tools ## Run the backend once (serve on $(BIND))
	cd $(BACKEND) && cargo run -- serve --bind $(BIND)

run-frontend: check-frontend-tools ## Run the frontend dev server (proxies /api to the backend)
	cd $(FRONTEND) && npx ng serve

# ---- local development ------------------------------------------------------

dev: ## Backend and frontend together, with auto-reload for the UI. Stop with Ctrl-C.
	@$(MAKE) -j2 --output-sync=target dev-backend dev-frontend

dev-backend: check-backend-tools
	cd $(BACKEND) && RUST_LOG=info cargo run -- serve --bind $(BIND)

dev-frontend: check-frontend-tools
	cd $(FRONTEND) && npx ng serve --configuration development

# ---- debug (verbose logs, backtraces, source maps) ---------------------------

debug: ## Like dev, with debug logging and Rust backtraces
	@$(MAKE) -j2 --output-sync=target debug-backend debug-frontend

debug-backend: check-backend-tools ## Backend with RUST_LOG=debug and full backtraces
	cd $(BACKEND) && RUST_LOG=debug RUST_BACKTRACE=full cargo run -- serve --bind $(BIND)

debug-frontend: check-frontend-tools ## Frontend dev server with source maps (open browser dev tools)
	cd $(FRONTEND) && npx ng serve --configuration development --source-map

# ---- verify -----------------------------------------------------------------

verify: verify-backend verify-frontend ## The gate: all checks for backend and frontend

verify-backend: check-backend-tools check-verify-tools
	$(MAKE) -C $(BACKEND) verify

verify-frontend: check-frontend-tools
	cd $(FRONTEND) && npm run format:check && npm run test:ci && npx ng build --configuration production
	cd $(FRONTEND) && npm audit --omit=dev --audit-level=high
	@cd $(FRONTEND) && npm audit --audit-level=high >/dev/null 2>&1 || echo "WARNING: npm audit reports advisories in build tooling (dev dependencies). Review with: cd $(FRONTEND) && npm audit"

clean: ## Remove build outputs
	cd $(BACKEND) && cargo clean
	rm -rf $(FRONTEND)/dist $(FRONTEND)/.angular
