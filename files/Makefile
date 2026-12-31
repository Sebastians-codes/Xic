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

# files into $(BINDIR) with its launcher entry and icon. What opens folders stays as it is.
install:
	cargo build --release --locked
	install -d $(BINDIR)
	install -m 755 target/release/files $(BINDIR)/files
	# the launcher entry, with the full path: a desktop session's PATH often lacks ~/.local/bin
	install -d $(APPDIR) $(ICONDIR)
	install -m 644 assets/files.svg $(ICONDIR)/files.svg
	sed 's|@BIN@|$(BINDIR)/files|' assets/files.desktop > $(APPDIR)/files.desktop
	chmod 644 $(APPDIR)/files.desktop
	-command -v update-desktop-database >/dev/null && update-desktop-database -q $(APPDIR)
	-command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -qtf $(DATADIR)/icons/hicolor

uninstall:
	rm -f $(BINDIR)/files $(APPDIR)/files.desktop $(ICONDIR)/files.svg

.PHONY: check run install uninstall
