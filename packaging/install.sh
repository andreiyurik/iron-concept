#!/bin/sh
set -eu

main() {
    base=${IRON_BASE_URL:-https://github.com/andreiyurik/iron-concept/releases/${IRON_VERSION:+download/v${IRON_VERSION#v}}}
    [ -n "${IRON_BASE_URL:-}" ] || [ -n "${IRON_VERSION:-}" ] || base=${base}latest/download
    [ -z "${IRON_BASE_URL:-}" ] || [ -z "${IRON_VERSION:-}" ] ||
        stop "IRON_BASE_URL already holds one version; leave IRON_VERSION out"
    way=auto
    downgrade=no
    for argument in "$@"; do
        case $argument in
            --user) way=user ;;
            --downgrade) downgrade=yes ;;
            --help) usage; return 0 ;;
            *) usage >&2; stop "unknown option $argument" ;;
        esac
    done
    [ "$way$downgrade" != useryes ] || stop "--downgrade is for the system package; with --user, only the one program is replaced"

    [ "$(uname -s)" = Linux ] || stop "this installer is for Linux; this system is $(uname -s)"
    case $(uname -m) in
        x86_64 | amd64) deb=iron_amd64.deb archive=iron-linux-x86_64.tar.gz ;;
        aarch64 | arm64) deb=iron_arm64.deb archive=iron-linux-aarch64.tar.gz ;;
        *) stop "IRON needs a 64-bit Intel, AMD, or ARM system; this one is $(uname -m)" ;;
    esac
    [ "$(getconf LONG_BIT 2>/dev/null)" = 64 ] || stop "this system runs 32-bit programs; IRON needs a 64-bit Linux"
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
    trap 'exit 130' HUP INT TERM
    room=$(df -Pk "$work" | awk 'NR == 2 { print $4 }')
    [ "$room" -ge 100000 ] || stop "$work has $((room / 1000)) MB free and the installation needs 100 MB; free some space and run this again"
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
  sh install.sh --downgrade
                         also accept a version older than the installed one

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
        curl -fsSL --retry 3 -o "$work/$1" "$base/$1" || stop "cannot download $base/$1; is this computer online, and is a proxy needed?"
    elif has wget; then
        wget -q -O "$work/$1" "$base/$1" || stop "cannot download $base/$1; is this computer online, and is a proxy needed?"
    else
        stop "curl or wget is needed to download IRON; install one of them and run this again"
    fi
}

install_package() {
    chmod 755 "$work"
    chmod 644 "$work/$deb"
    offered=$(dpkg-deb --field "$work/$deb" Version)
    installed=$(installed_version)
    refuse_older_than_the_data_left_behind
    if [ -n "$installed" ] && dpkg --compare-versions "$offered" lt "$installed"; then
        [ "$downgrade" = yes ] || stop "version $installed is installed and this is the older $offered, so nothing was changed. Going back also brings back the data as it was before the upgrade and sets newer history aside in /var/backups/iron. To do that, run this again with --downgrade"
    fi
    set -- apt-get install -y -o DPkg::Lock::Timeout=120 --no-install-recommends --allow-downgrades "$work/$deb"
    if [ "$(id -u)" != 0 ]; then
        echo "Installing a system package needs your administrator password."
        sudo true || stop "nothing was changed: this account may not install system packages. Run this again with --user to install for yourself only"
        set -- sudo "$@"
    fi
    "$@" || package_failed
    run=iron
    found=$(command -v iron || true)
    if ! [ "$found" -ef /usr/bin/iron ]; then
        run=/usr/bin/iron
        [ -z "$found" ] || echo "Another copy, $found, answers to the short name iron. Remove it to use the new one."
    fi
    echo
    echo "Installed: $(/usr/bin/iron version). To remove it: sudo apt remove iron"
    has git || echo "Git is not installed. It keeps the history of a project's files: sudo apt install git"
}

installed_version() {
    case $(dpkg_field Status) in
        '' | *' config-files' | *' not-installed') ;;
        *) dpkg_field Version ;;
    esac
}

dpkg_field() {
    dpkg-query --show --showformat="\${$1}" iron 2>/dev/null || true
}

refuse_older_than_the_data_left_behind() {
    [ -z "$installed" ] && [ -d /var/lib/iron ] || return 0
    left_by=$(dpkg_field Version)
    [ -n "$left_by" ] && dpkg --compare-versions "$offered" lt "$left_by" || return 0
    stop "the data in /var/lib/iron was written by version $left_by, which was removed, and this is the older $offered, so nothing was changed. Install $left_by or later, or move that folder away to start with no history"
}

package_failed() {
    state=$(dpkg_field Status)
    now=$(installed_version)
    if [ "$now" = "$installed" ] && { [ -z "$now" ] || [ "$state" = "install ok installed" ]; }; then
        stop "nothing was changed; the lines above say why"
    fi
    stop "the installation stopped halfway: version $now is in place, state '$state'. A running site may be stopped. The lines above say why; see also: journalctl -u iron. To finish it: sudo dpkg --configure -a"
}

install_for_user() {
    [ -n "${HOME:-}" ] || stop "the variable HOME is not set, so there is no personal folder to install into"
    target=$HOME/.local/bin
    [ ! -d "$target/iron" ] || stop "$target/iron is a folder; move it away and run this again"
    mkdir -p "$target"
    tar -xzf "$work/$archive" -C "$work" || stop "cannot unpack $archive in $work, so nothing was installed; is the disk full?"
    cp "$work/iron/iron" "$target/iron.new" || {
        rm -f "$target/iron.new"
        stop "cannot write to $target, so nothing was installed; is the disk full?"
    }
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
        advice="echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/"
        case ${SHELL:-} in
            */zsh) advice=${advice}.zshrc ;;
            */bash) advice=${advice}.bashrc ;;
            */fish) advice='fish_add_path ~/.local/bin' ;;
            *) advice=${advice}.profile ;;
        esac
        echo "Your terminal does not find it by the short name yet. Run this once, then open a new terminal:"
        echo "  $advice"
    fi
}

{ main "$@"; exit; }
