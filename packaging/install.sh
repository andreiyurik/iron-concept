#!/bin/sh
set -eu

main() {
    base=${IRON_BASE_URL:-https://github.com/andreiyurik/iron-concept/releases/${IRON_VERSION:+download/v$IRON_VERSION}}
    [ -n "${IRON_BASE_URL:-}" ] || [ -n "${IRON_VERSION:-}" ] || base=${base}latest/download
    way=auto
    for argument in "$@"; do
        case $argument in
            --user) way=user ;;
            --help) usage; return 0 ;;
            *) usage >&2; stop "unknown option $argument" ;;
        esac
    done

    [ "$(uname -s)" = Linux ] || stop "this installer is for Linux; this system is $(uname -s)"
    case $(uname -m) in
        x86_64 | amd64) deb=iron_amd64.deb archive=iron-linux-x86_64.tar.gz ;;
        aarch64 | arm64) deb=iron_arm64.deb archive=iron-linux-aarch64.tar.gz ;;
        *) stop "IRON needs a 64-bit Intel, AMD, or ARM system; this one is $(uname -m)" ;;
    esac
    new_enough_glibc || stop "IRON needs Debian 12, Ubuntu 22.04, or another Linux with glibc 2.34 or later"
    for tool in sha256sum tar; do
        has "$tool" || stop "the program $tool is missing; install it and run this again"
    done

    if [ "$way" = auto ]; then
        way=user
        if has apt-get && has dpkg && { [ "$(id -u)" = 0 ] || has sudo; }; then way=package; fi
    fi
    if [ "$way" = package ]; then file=$deb; else file=$archive; fi

    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    trap 'exit 130' INT TERM
    echo "Downloading $file"
    fetch "$file"
    fetch SHA256SUMS
    (cd "$work" && grep " [ *]\{0,1\}$file\$" SHA256SUMS >expected && sha256sum -c expected >/dev/null 2>&1) ||
        stop "$file does not match its checksum, so nothing was installed; the download may be damaged: run this again"

    if [ "$way" = package ]; then install_package; else install_for_user; fi
    echo
    echo "Next, start a simulated pump station:"
    echo "  $run new my_station --template pump_station"
    echo "  cd my_station"
    echo "  $run dev"
}

usage() {
    cat <<'TEXT'
Install or upgrade IRON.

  sh install.sh          Debian and Ubuntu: the system package, with sudo.
                         Any other Linux: the same as --user.
  sh install.sh --user   one program in ~/.local/bin; no administrator needed

Environment: IRON_VERSION=0.1.0 picks a version; IRON_BASE_URL is another
place to download from, such as a folder served inside the plant.
TEXT
}

stop() {
    echo "iron install: $1" >&2
    exit 1
}

has() {
    command -v "$1" >/dev/null 2>&1
}

new_enough_glibc() {
    version=$(getconf GNU_LIBC_VERSION 2>/dev/null) || return 1
    version=${version#glibc }
    major=${version%%.*}
    minor=${version#*.}
    minor=${minor%%.*}
    [ "$major" -gt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -ge 34 ]; }
}

fetch() {
    if has curl; then
        curl -fsSL --retry 3 -o "$work/$1" "$base/$1" || stop "cannot download $base/$1"
    elif has wget; then
        wget -q -O "$work/$1" "$base/$1" || stop "cannot download $base/$1"
    else
        stop "curl or wget is needed to download IRON; install one of them and run this again"
    fi
}

install_package() {
    chmod 755 "$work"
    chmod 644 "$work/$deb"
    set -- apt-get install -y --allow-downgrades "$work/$deb"
    if [ "$(id -u)" != 0 ]; then
        echo "Installing a system package needs your administrator password."
        set -- sudo "$@"
    fi
    "$@" || stop "the package was not installed; the lines above say why"
    run=iron
    echo
    echo "Installed: $(/usr/bin/iron version). To remove it: sudo apt remove iron"
}

install_for_user() {
    target=$HOME/.local/bin
    mkdir -p "$target"
    tar -xzf "$work/$archive" -C "$work"
    cp "$work/iron/iron" "$target/iron.new"
    chmod 755 "$target/iron.new"
    "$target/iron.new" version >/dev/null || {
        rm -f "$target/iron.new"
        stop "the program does not start on this system, so nothing was installed"
    }
    mv -f "$target/iron.new" "$target/iron"
    echo
    echo "Installed: $("$target/iron" version) in $target. To remove it: rm $target/iron"
    run=iron
    if [ "$(command -v iron 2>/dev/null)" != "$target/iron" ]; then
        run=$target/iron
        echo "Your terminal does not find it by the short name yet. To fix that, run this and open a new terminal:"
        echo "  echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.profile"
    fi
}

main "$@"
