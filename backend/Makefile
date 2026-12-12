# `make verify` is the gate. It runs the same checks as CI.
# See docs/guardrails/architecture.md ("CI gate").

.PHONY: verify fmt check clippy test deny

verify: fmt check clippy test deny

fmt:
	cargo fmt --all -- --check

check:
	cargo check --workspace --all-targets

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace

deny:
	cargo deny check
