# Tracersaurus: build, run, release and verify backend and frontend.
# Run `make help` for the list of targets.

BACKEND  := backend
FRONTEND := frontend
RUST_TOOLCHAIN := $(shell awk -F '"' '/^channel =/ {print $$2; exit}' $(BACKEND)/rust-toolchain.toml)
RUST_PATH = $$(dirname "$$(rustup which --toolchain $(RUST_TOOLCHAIN) rustc)")
RUST_CARGO = env PATH="$(RUST_PATH):$$PATH" rustup run $(RUST_TOOLCHAIN) cargo
BIND     ?= 127.0.0.1:8080
# Local Postgres for `make dev` (dev mode needs a database). Fixed example password, loopback only.
DEV_DB_NAME  ?= tracersaurus-dev-db
DEV_DB_PORT  ?= 55432
DEV_DB_URL   ?= postgres://tracersaurus:dev-only@127.0.0.1:$(DEV_DB_PORT)/tracersaurus
BACKEND_IMAGE ?= tracersaurus:local
FRONTEND_IMAGE ?= tracersaurus-ui:local
# Frontend dev server runs in Node from the same pinned image as frontend/Dockerfile, so the host Node version does not matter.
NODE_DEV_IMAGE ?= node:26.15.1-trixie-slim@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e
# Host network so the proxy reaches the backend on 127.0.0.1 and the UI is on http://localhost:4200.
NODE_DEV_RUN = docker run --rm --network host --user $$(id -u):$$(id -g) -e HOME=/tmp -e NG_CLI_ANALYTICS=false \
  -v $(CURDIR)/api:/api -v $(CURDIR)/$(FRONTEND):/work -w /work $(NODE_DEV_IMAGE)
# Image scanner, pinned by digest (a tag can be moved). Update tag and digest together.
TRIVY_IMAGE := aquasec/trivy:0.77.0@sha256:6c905f47039ccead7e05e9c452b9a880e02d5a410d7eb6b70fa71fd9f7f54a36

# need(tool, hint): fail with a clear message when a required tool is missing.
define need
@command -v $(1) >/dev/null 2>&1 || { echo "error: '$(1)' is required but not found. $(2)"; exit 1; }
endef

.DEFAULT_GOAL := help
.PHONY: help check-tools check-backend-tools check-frontend-tools check-verify-tools install build build-backend build-frontend release release-backend release-frontend \
        run run-backend run-frontend dev bootstrap nuke dev-db dev-db-stop dev-migrate dev-backend dev-worker dev-frontend debug debug-backend debug-frontend \
        verify verify-backend verify-frontend verify-ci clean \
        docker-build-backend docker-test-backend docker-scan-backend \
        docker-build-frontend docker-test-frontend docker-scan-frontend \
        docker-test-gateway helm-test kind-test-helm keycloak-test security \
        docker-build stack-up stack-down stack-reset stack-logs stack-test stack-up-dev stack-down-dev stack-logs-dev

help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-18s %s\n", $$1, $$2}'

check-backend-tools:
	$(call need,rustup,Install Rust with rustup: https://rustup.rs)
	@test -n "$(RUST_TOOLCHAIN)" || { echo "error: could not read Rust toolchain from $(BACKEND)/rust-toolchain.toml"; exit 1; }
	@rustup run $(RUST_TOOLCHAIN) cargo --version >/dev/null 2>&1 || { echo "error: Rust toolchain $(RUST_TOOLCHAIN) is not installed. Run 'cd $(BACKEND) && rustup toolchain install'."; exit 1; }
	@rustup run $(RUST_TOOLCHAIN) rustc --version >/dev/null

check-frontend-tools:
	$(call need,node,Install Node.js 20.19+ / 22.12+ / 24+ / 26: https://nodejs.org)
	$(call need,npm,npm ships with Node.js: https://nodejs.org)
	@test -d $(FRONTEND)/node_modules || { echo "error: frontend dependencies missing. Run 'make install'."; exit 1; }

check-verify-tools:
	$(call need,cargo-deny,Install with: cargo install cargo-deny --locked)
	$(call need,jq,Install jq: https://jqlang.org/download/)

check-tools: check-backend-tools check-frontend-tools check-verify-tools ## Check that required tools are installed
	@echo "cargo:      $$(rustup run $(RUST_TOOLCHAIN) cargo --version)"
	@echo "rustc:      $$(rustup run $(RUST_TOOLCHAIN) rustc --version)"
	@echo "cargo-deny: $$(cargo-deny --version)"
	@echo "jq:         $$(jq --version)"
	@echo "node:       $$(node --version)"
	@echo "npm:        $$(npm --version)"

install: ## Install frontend dependencies (npm ci)
	$(call need,node,Install Node.js 20.19+ / 22.12+ / 24+ / 26: https://nodejs.org)
	$(call need,npm,npm ships with Node.js: https://nodejs.org)
	cd $(FRONTEND) && npm ci

# ---- build (development profile) -------------------------------------------

build: build-backend build-frontend ## Build backend and frontend (development)

build-backend: check-backend-tools ## Build the backend (debug profile)
	cd $(BACKEND) && $(RUST_CARGO) build

build-frontend: check-frontend-tools ## Build the frontend (development configuration)
	cd $(FRONTEND) && npm run build -- --configuration development

# ---- release (optimized artifacts) -----------------------------------------

release: release-backend release-frontend ## Optimized builds: backend/target/release, frontend/dist

release-backend: check-backend-tools ## Build the optimized backend binary
	cd $(BACKEND) && $(RUST_CARGO) build --release --locked

release-frontend: check-frontend-tools ## Build the optimized frontend bundle
	cd $(FRONTEND) && npm run build -- --configuration production

# ---- run (optimized, no watch) ---------------------------------------------

run: ## Run backend and frontend dev servers together (alias for dev)
	@$(MAKE) dev

run-backend: check-backend-tools ## Run the backend once (serve on $(BIND))
	cd $(BACKEND) && $(RUST_CARGO) run -- serve --bind $(BIND)

run-frontend: check-frontend-tools ## Run the frontend dev server (proxies /api to the backend)
	cd $(FRONTEND) && npm start

# ---- local development ------------------------------------------------------

dev: ## Backend, SBOM worker and frontend together, with auto-reload for the UI. Stop with Ctrl-C.
	@$(MAKE) -j3 --output-sync=line dev-backend dev-worker dev-frontend

dev-db: ## Start the local dev Postgres (docker; data kept in a volume)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	@if docker inspect $(DEV_DB_NAME) >/dev/null 2>&1; then docker start $(DEV_DB_NAME) >/dev/null; \
	else docker run -d --name $(DEV_DB_NAME) -p 127.0.0.1:$(DEV_DB_PORT):5432 \
	  -e POSTGRES_USER=tracersaurus -e POSTGRES_PASSWORD=dev-only -e POSTGRES_DB=tracersaurus \
	  -v $(DEV_DB_NAME):/var/lib/postgresql/data postgres:17-alpine >/dev/null; fi
	@until docker exec $(DEV_DB_NAME) pg_isready -q -h 127.0.0.1 -U tracersaurus -d tracersaurus; do sleep 1; done
	@echo "dev database ready: $(DEV_DB_URL)"

dev-db-stop: ## Stop the local dev Postgres (data is kept)
	docker stop $(DEV_DB_NAME)

bootstrap: ## Fill the dev database with example data (needs `make dev` running)
	@TRACERSAURUS_URL=http://$(BIND) node $(BACKEND)/scripts/dev-data.mjs bootstrap

nuke: dev-db ## Delete all data in the local dev database (asks first; YES=1 to skip)
	@DEV_DB_NAME=$(DEV_DB_NAME) node $(BACKEND)/scripts/dev-data.mjs nuke $(if $(YES),--yes)

dev-migrate: check-backend-tools dev-db
	cd $(BACKEND) && export TRACERSAURUS_DATABASE_URL="$${TRACERSAURUS_DATABASE_URL:-$(DEV_DB_URL)}" && $(RUST_CARGO) run -q -- migrate

dev-backend: dev-migrate
	cd $(BACKEND) && export TRACERSAURUS_DATABASE_URL="$${TRACERSAURUS_DATABASE_URL:-$(DEV_DB_URL)}" && RUST_LOG=info $(RUST_CARGO) run -- serve --dev-mode --bind $(BIND)

dev-worker: dev-migrate
	cd $(BACKEND) && export TRACERSAURUS_DATABASE_URL="$${TRACERSAURUS_DATABASE_URL:-$(DEV_DB_URL)}" && RUST_LOG=info $(RUST_CARGO) run -q -- worker

dev-frontend:
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	$(NODE_DEV_RUN) sh -c 'npm ci --no-audit --no-fund && npm start -- --configuration development'

# ---- debug (verbose logs, backtraces, source maps) ---------------------------

debug: ## Like dev, with debug logging and Rust backtraces
	@$(MAKE) -j3 --output-sync=line debug-backend dev-worker debug-frontend

debug-backend: dev-migrate ## Backend with RUST_LOG=debug and full backtraces
	cd $(BACKEND) && export TRACERSAURUS_DATABASE_URL="$${TRACERSAURUS_DATABASE_URL:-$(DEV_DB_URL)}" && RUST_LOG=debug RUST_BACKTRACE=full $(RUST_CARGO) run -- serve --dev-mode --bind $(BIND)

debug-frontend: ## Frontend dev server with source maps (open browser dev tools)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	$(NODE_DEV_RUN) sh -c 'npm ci --no-audit --no-fund && npm start -- --configuration development --source-map'

# ---- verify -----------------------------------------------------------------

verify: verify-ci verify-backend verify-frontend ## The gate: all checks for CI scripts, backend and frontend

verify-ci: ## Test and run the CI gates (approval labels, no --dev-mode in deployments, traceability)
	.github/scripts/approval-gate.test.sh
	.github/scripts/no-dev-mode-in-deploy.test.sh
	.github/scripts/no-dev-mode-in-deploy.sh
	deploy/apisix/lint.test.sh
	deploy/apisix/lint.sh
	deploy/check-ui-headers.test.sh
	deploy/pipeline/record-release.test.sh
	node --test deploy/auth0/post-login-action.test.cjs
	.github/scripts/openapi-breaking.test.sh
	.github/scripts/openapi-lint.sh
	.github/scripts/traceability-check.test.sh
	.github/scripts/traceability-check.sh docs/requirements docs/requirements/features

verify-backend: check-backend-tools check-verify-tools
	env PATH="$(RUST_PATH):$$PATH" $(MAKE) -C $(BACKEND) verify CARGO="rustup run $(RUST_TOOLCHAIN) cargo"

verify-frontend: check-frontend-tools
	cd $(FRONTEND) && npm run format:check && npm run lint && node --test tests/eslint-ban.test.mjs && npm run test:ci && npm run build -- --configuration production
	cd $(FRONTEND) && node --test tests/self-hosted-assets.test.mjs
	# Browser tests: set PLAYWRIGHT_CHROMIUM_EXECUTABLE to use a Chromium that is not Playwright's own.
	cd $(FRONTEND) && npm run e2e
	cd $(FRONTEND) && npm audit --omit=dev --audit-level=high
	@cd $(FRONTEND) && npm audit --audit-level=high >/dev/null 2>&1 || echo "WARNING: npm audit reports advisories in build tooling (dev dependencies). Review with: cd $(FRONTEND) && npm audit"

# ---- container images (need Docker; run in CI by .github/workflows/backend-image.yml
# and frontend-image.yml)

docker-build-backend: ## Build the backend image (BACKEND_IMAGE, default tracersaurus:local)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	docker build --build-context api=api -t $(BACKEND_IMAGE) $(BACKEND)

docker-test-backend: docker-build-backend ## Test the backend image: non-root, no shell, no --dev-mode, serve answers /healthz
	$(BACKEND)/scripts/test-image.sh $(BACKEND_IMAGE)

docker-scan-backend: docker-build-backend ## Scan the backend image for HIGH/CRITICAL vulnerabilities and secrets
	mkdir -p $(BACKEND)/target
	docker save -o $(BACKEND)/target/backend-image.tar $(BACKEND_IMAGE)
	docker run --rm -v $(CURDIR)/$(BACKEND)/target/backend-image.tar:/image.tar:ro -v $(CURDIR)/.trivyignore:/.trivyignore:ro $(TRIVY_IMAGE) \
	  image --input /image.tar --scanners vuln,secret --severity HIGH,CRITICAL --exit-code 1 --no-progress --ignorefile /.trivyignore

docker-build-frontend: ## Build the UI image (FRONTEND_IMAGE, default tracersaurus-ui:local)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	docker build --build-context api=api -t $(FRONTEND_IMAGE) $(FRONTEND)

docker-test-frontend: docker-build-frontend ## Test the UI image: non-root, runtime config from env, headers, caching
	$(FRONTEND)/scripts/test-image.sh $(FRONTEND_IMAGE)

docker-scan-frontend: docker-build-frontend ## Scan the UI image for HIGH/CRITICAL vulnerabilities and secrets
	mkdir -p $(FRONTEND)/dist
	docker save -o $(FRONTEND)/dist/frontend-image.tar $(FRONTEND_IMAGE)
	docker run --rm -v $(CURDIR)/$(FRONTEND)/dist/frontend-image.tar:/image.tar:ro -v $(CURDIR)/.trivyignore:/.trivyignore:ro $(TRIVY_IMAGE) \
	  image --input /image.tar --scanners vuln,secret --severity HIGH,CRITICAL --exit-code 1 --no-progress --ignorefile /.trivyignore

docker-test-gateway: ## Test the APISIX gateway configuration against stub services (needs Docker, openssl, curl, python3)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	deploy/apisix/test/run.sh

helm-test: ## Lint, render and validate the Helm chart (helm or docker, curl)
	deploy/helm/test.sh

security: ## Dependency audits (cargo audit, npm audit); scans of images, secrets and the cluster run in CI
	cd $(BACKEND) && $(RUST_CARGO) audit --deny warnings --ignore RUSTSEC-2026-0542
	cd $(FRONTEND) && npm audit --audit-level=high

kind-test-helm: ## Install, upgrade and roll back the chart in a kind cluster (docker, kind, kubectl, helm)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	$(call need,kind,Install kind: https://kind.sigs.k8s.io/)
	$(call need,kubectl,Install kubectl: https://kubernetes.io/docs/tasks/tools/)
	$(call need,helm,Install Helm: https://helm.sh/docs/intro/install/)
	deploy/helm/kind-test.sh

keycloak-test: ## Run the Keycloak example against the real backend and gateway (docker, java 21, jq, a built backend, Postgres)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	$(call need,java,Install Java 21)
	$(call need,jq,Install jq)
	cd $(BACKEND) && $(RUST_CARGO) build -p tracersaurus
	$(BACKEND)/scripts/with-postgres.sh deploy/keycloak/test/run.sh

# ---- local stack (Docker Compose, docs/guides/compose.md)

docker-build: docker-build-backend docker-build-frontend ## Build the backend and UI images

stack-up: ## Local stack with a gateway, login and database: https://localhost:9443 (docker compose, openssl)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	$(call need,openssl,Install openssl)
	deploy/compose/stack.sh up

stack-up-dev: ## Dev stack in containers, no Keycloak or gateway: http://localhost:4200 (dev mode, docker compose)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	deploy/compose/stack.sh up-dev

stack-down-dev: ## Stop the dev stack (the database is kept)
	deploy/compose/stack.sh down-dev

stack-logs-dev: ## Follow the logs of the dev stack (SERVICE=frontend for one)
	deploy/compose/stack.sh logs-dev $(SERVICE)

stack-down: ## Stop the local stack (the database is kept)
	deploy/compose/stack.sh down

stack-reset: ## Stop the local stack and delete its database
	deploy/compose/stack.sh reset

stack-logs: ## Follow the logs of the local stack (SERVICE=backend for one)
	deploy/compose/stack.sh logs $(SERVICE)

stack-test: ## Start the stack with the test realm and check the end-to-end roles through the gateway (docker, jq, curl)
	$(call need,docker,Install Docker: https://docs.docker.com/get-docker/)
	$(call need,jq,Install jq)
	deploy/compose/test.sh

clean: ## Remove build outputs
	cd $(BACKEND) && cargo clean
	rm -rf $(FRONTEND)/dist $(FRONTEND)/.angular
