check:	## the gate
	cargo fmt --all --check
	cargo clippy --all-targets --quiet -- -D warnings
	cargo test --quiet

run:
	cargo run --release --quiet

.PHONY: check run
