#!/bin/sh
# Installs xic, xiq and their programs (files, pulse, copies, shots) for the
# user who runs it, or brings them up to date:
#   sh install.sh                    on Arch, or what is made from it
#   sh install.sh --terminal NAME    with a terminal too: ghostty, foot or hyq
#   sh install.sh --no-packages      without looking at what else is installed
# It has pacman install what is missing of what they need, builds what is not
# installed yet into ~/.local/bin, links the session's files (session/) into the
# home, gives the lock screen its PAM service and puts xic on the login screen.
# It asks nothing but sudo's password, for four things only: the packages, that
# service, that entry, and CAP_SYS_NICE for xic. Run again it does what is left to do. Nothing that runs is touched:
# the next login has the new ones, and `sh scripts/xic-back.sh` puts the old
# ones back.
#   XIC_PAM_DIR=DIR    default /etc/pam.d
#   XIC_LOGIN_DIR=DIR  default /usr/share/wayland-sessions
#   XIC_SYS_DIR=DIR    default /sys
#   XIC_APPS_DIR=DIR   default /usr/share/applications
set -eu
repo=$(cd "$(dirname "$0")" && pwd -P)
PATH=$HOME/.cargo/bin:$PATH
pam=${XIC_PAM_DIR:-/etc/pam.d}/xiq-lock
# Where every login screen looks; not all do in /usr/local.
login=${XIC_LOGIN_DIR:-/usr/share/wayland-sessions}/xic.desktop
sys=${XIC_SYS_DIR:-/sys}
apps=${XIC_APPS_DIR:-/usr/share/applications}
# Beside this repo, where hyq is cloned to if it is picked.
hyq=$(dirname "$repo")/hyq

packages=yes
terminal=
while [ $# -gt 0 ]; do
    case $1:${2-} in
    --no-packages:*) packages=no ;;
    --terminal:ghostty | --terminal:foot | --terminal:hyq)
        terminal=$2
        shift
        ;;
    *)
        echo "usage: sh install.sh [--terminal ghostty|foot|hyq] [--no-packages]" >&2
        exit 2
        ;;
    esac
    shift
done
if [ "$(id -u)" = 0 ]; then
    echo "install.sh: run it as yourself, without sudo: it installs into your home" >&2
    exit 1
fi

rust_works() {
    cargo --version >/dev/null 2>&1
}

# Succeeds if a package is installed, or another that stands in for it.
have() {
    pacman -T "$1" >/dev/null 2>&1
}

# has_card VENDOR: whether there is a graphics card of that PCI vendor.
has_card() {
    cat "$sys"/class/drm/card*/device/vendor 2>/dev/null | grep -qx "$1"
}

have_hyq() {
    [ -x "$HOME/.local/bin/hyq" ] || command -v hyq >/dev/null
}

# What they need, as Arch's packages. README.md says what each is for: a
# new one goes into both. Other compositors are never among them, and a terminal
# only if one was asked for.
wanted() {
    # To build them. libxkbcommon has xkbcli too, which makes the keymaps of
    # the keyboard layouts chosen, and brings xkeyboard-config.
    echo gcc pkgconf dbus libxkbcommon
    rust_works || command -v rustup >/dev/null || echo rustup
    # What draws. NVIDIA's driver comes with a kernel module, which is for the
    # user to choose: see below.
    echo mesa vulkan-icd-loader noto-fonts librsvg
    ! has_card 0x1002 || echo vulkan-radeon
    ! has_card 0x8086 || echo vulkan-intel
    # Sound, and screens shared.
    echo pipewire pipewire-audio wireplumber libpulse
    # Not over PulseAudio or JACK themselves: those are for the user to replace.
    # ffmpeg needs a JACK, and pacman left to pick one takes the other.
    have pulse-native-provider || echo pipewire-pulse
    have jack || echo pipewire-jack
    echo xdg-desktop-portal-gtk
    # Programs they start. xdg-terminal-exec has GTK's programs open the
    # terminal that is chosen in the settings; they have a list of their own
    # without it.
    echo xwayland-satellite ffmpeg fd curl libnotify xdg-utils xdg-terminal-exec
    [ -z "$(ls "$sys/class/backlight" 2>/dev/null)" ] || echo brightnessctl
    case $terminal in
    # To build it: its Makefile and .cargo/config.toml.
    hyq) have_hyq || echo make clang lld ;;
    *) echo "$terminal" ;;
    esac
}

if [ "$packages" = no ]; then
    :
elif ! command -v pacman >/dev/null; then
    echo "There is no pacman here, so what is missing is not installed: README.md has the list."
else
    # Names what is missing, and fails if anything is.
    # shellcheck disable=SC2046
    missing=$(pacman -T $(wanted)) || true
    if [ -n "$missing" ]; then
        echo "Missing, so pacman installs:" $missing
        # shellcheck disable=SC2086
        if ! sudo pacman -S --needed --noconfirm $missing; then
            echo "install.sh: the packages are not installed, so nothing else was done." >&2
            echo "If pacman did not find some, update first: sudo pacman -Syu" >&2
            echo "To go on without them: sh install.sh --no-packages" >&2
            exit 1
        fi
    fi
    if has_card 0x10de && ! have nvidia-utils && ! have vulkan-nouveau; then
        echo "The NVIDIA card has no Vulkan driver yet: https://wiki.archlinux.org/title/NVIDIA"
    fi
fi

# A fresh rustup has no toolchain.
if ! rust_works && command -v rustup >/dev/null; then
    echo "Rust: getting the stable toolchain"
    rustup default stable || true
fi
if ! rust_works; then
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
put pulse-record.service .config/systemd/user

if [ "$(cat "$repo/pam/xiq-lock")" != "$(cat "$pam" 2>/dev/null)" ]; then
    echo "$pam: installing"
    sudo install -m 644 "$repo/pam/xiq-lock" "$pam"
fi

# Login screens take what an entry runs apart at the spaces, quoted or not, and
# hand it to a shell; % means something in an entry.
case $repo in
*[[:space:]\"\'\\\$\`%\*\?\[\&\|\;\<\>\(\)]*)
    echo "xic is not put on the login screen: there is a space or a sign such as % in" \
        "$repo. Rename the folder and run this again" >&2
    ;;
*)
    entry=$(sed "s|@repo@|$repo|" "$repo/session/xic.desktop")
    if [ "$entry" != "$(cat "$login" 2>/dev/null)" ]; then
        echo "$login: installing"
        echo "$entry" | sudo install -D -m 644 /dev/stdin "$login"
    fi
    ;;
esac

# After all a login needs, so that none of it waits for them.
for name in files pulse copies shots; do
    if sh "$repo/scripts/install-built.sh" "$name" --check; then
        echo "$name: up to date"
    else
        echo "$name: building"
        if ! sh "$repo/scripts/install-built.sh" "$name"; then
            echo "install.sh: xic and xiq are installed, $name is not; run this again to retry it" >&2
            exit 1
        fi
    fi
done
echo "Installed. Log out and pick xic on the login screen; the next login has what is new."
echo "Without a login screen: sh $repo/scripts/xic-session.sh --unlocked, on a text terminal"

if [ "$terminal" = hyq ] && ! have_hyq; then
    echo "hyq: building"
    if ! { [ -e "$hyq/Makefile" ] || git clone https://codeberg.org/pmp/hyq.git "$hyq"; } ||
        ! make -C "$hyq" install; then
        echo "install.sh: everything but hyq is installed; run this again to retry it" >&2
        exit 1
    fi
fi
# What Super+Return opens: any that says it is one can be chosen
# (xiq/src/services/defaults.rs).
if ! have ghostty && ! have foot && ! have_hyq &&
    ! grep -qs '^Categories=.*TerminalEmulator' "$apps"/*.desktop "$HOME"/.local/share/applications/*.desktop; then
    echo "Super+Return has no terminal to open yet: sh install.sh --terminal hyq (or ghostty, or foot)"
fi
