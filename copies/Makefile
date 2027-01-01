check:	## the gate
	cargo fmt --all --check
	cargo clippy --all-targets --quiet -- -D warnings
	cargo test --quiet

run:
	cargo run --release --quiet

install:	## into ~/.local/bin, with its launcher entry and icon
	sh ../scripts/install-built.sh copies

.PHONY: check run install
