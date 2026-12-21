# `make verify` is the gate. It runs the same checks as CI.
# See docs/guardrails/architecture.md ("CI gate").

.PHONY: verify fmt check clippy test deny layers

CARGO ?= cargo

verify: fmt layers check clippy test deny

fmt:
	$(CARGO) fmt --all -- --check

check:
	$(CARGO) check --workspace --all-targets

clippy:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

# Database tests need a Postgres server they may create databases on (ADR 0014, C1).
# with-postgres.sh starts a throwaway cluster, or uses TRACERSAURUS_TEST_DATABASE_URL.
test:
	scripts/with-postgres.sh $(CARGO) test --workspace

deny:
	cargo deny check

# Dependency direction between layers (T1.1): test the check, then run it.
layers:
	scripts/check-layers.test.sh
	scripts/check-layers.sh
