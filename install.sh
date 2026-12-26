#!/bin/sh
# Installs xic and xiq for the user who runs it, or brings them up to date:
#   sh install.sh
# It builds what is not installed yet into ~/.local/bin, links the session's
# files (session/) into the home, and gives the lock screen its PAM service. It
# asks for sudo for two things only: that service, and CAP_SYS_NICE for xic.
# Run again it does what is left to do. Nothing that runs is touched: the next
# login has the new ones, and `sh scripts/xic-back.sh` puts the old ones back.
# What it needs is in README.md.
#   XIC_PAM_DIR=DIR    default /etc/pam.d
set -eu
repo=$(cd "$(dirname "$0")" && pwd -P)
PATH=$HOME/.cargo/bin:$PATH
pam=${XIC_PAM_DIR:-/etc/pam.d}/xiq-lock

if [ "$(id -u)" = 0 ]; then
    echo "install.sh: run it as yourself, without sudo: it installs into your home" >&2
    exit 1
fi
if ! cargo --version >/dev/null 2>&1; then
    echo "install.sh: cargo does not work; install rust first (https://rustup.rs)" >&2
    exit 1
fi

for name in xiq xic; do
    if sh "$repo/scripts/xic-back.sh" --held; then
        echo "$name: left alone, as you went back from this version"
    elif sh "$repo/scripts/install-built.sh" "$name" --check; then
        echo "$name: up to date"
    else
        echo "$name: building"
        sh "$repo/scripts/install-built.sh" "$name"
    fi
done

# put FILE FOLDER: links session/FILE into that folder of the home. What
# somebody put there on purpose stays; a link that leads nowhere does not.
put() {
    link=$HOME/$2/$1
    [ "$(readlink "$link")" != "$repo/session/$1" ] || return 0
    if [ -e "$link" ]; then
        echo "$link: there already and not this repo's, so it stays"
        return 0
    fi
    mkdir -p "$HOME/$2"
    ln -sfn "$repo/session/$1" "$link"
    echo "$link: linked"
}
put xic-session.target .config/systemd/user
put xic-shutdown.target .config/systemd/user
put xic-portals.conf .config/xdg-desktop-portal
put xic.portal .local/share/xdg-desktop-portal/portals

if ! cmp -s "$repo/pam/xiq-lock" "$pam"; then
    echo "$pam: installing"
    sudo install -m 644 "$repo/pam/xiq-lock" "$pam"
fi
echo "Installed. The next login has them."
