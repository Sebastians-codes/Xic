BINDIR ?= $(HOME)/.local/bin
DATADIR ?= $(HOME)/.local/share
APPDIR ?= $(DATADIR)/applications
ICONDIR ?= $(DATADIR)/icons/hicolor/scalable/apps

check:	## the gate
	cargo fmt --all --check
	cargo clippy --all-targets --quiet -- -D warnings
	cargo test --quiet

run:
	cargo run --release --quiet

# into ~/.local/bin, with its launcher entry and icon. What opens folders stays as it is.
install:
	sh ../scripts/install-built.sh files

uninstall:
	rm -f $(BINDIR)/files $(APPDIR)/files.desktop $(ICONDIR)/files.svg

.PHONY: check run install uninstall
