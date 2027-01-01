check:	## the gate
	cargo fmt --all --check
	cargo clippy --all-targets --quiet -- -D warnings
	cargo test --quiet

.PHONY: check
