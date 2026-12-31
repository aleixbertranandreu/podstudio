#!/bin/sh
# Installs or updates PodStudio and its `podstudio` command:
#   curl -fsSL https://aleixbertranandreu.github.io/podstudio/install.sh | sh
#
# It uses your distribution's packages when there is one, and the AppImage in ~/.local
# when there isn't. Nothing else is changed.
set -eu

REPO=https://github.com/aleixbertranandreu/podstudio

say() { printf '%s\n' "$*"; }
fail() { printf 'PodStudio: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

root() {
    if [ "$(id -u)" = 0 ]; then "$@"
    elif has sudo; then sudo "$@"
    else fail "installing packages needs sudo"
    fi
}

fetch() { curl -fsSL --retry 2 -o "$2" "$1" || fail "couldn't download $1"; }

install_command() {
    fetch "$FILES/podstudio-cli-linux-$ARCH.tar.gz" "$TMP/cli.tar.gz"
    tar -xzf "$TMP/cli.tar.gz" -C "$TMP" podstudio
}

# Packages bring the command since 3.3. Before, this script left it here, where it's found first.
update_old_command() {
    [ -e /usr/local/bin/podstudio ] || return 0
    install_command
    root install -Dm755 "$TMP/podstudio" /usr/local/bin/podstudio
}

debian() {
    fetch "$FILES/PodStudio_${VERSION}_$DEB_ARCH.deb" "$TMP/podstudio.deb"
    # apt reads the package as its own user.
    chmod 755 "$TMP"
    root apt-get update -q
    root apt-get install -y "$TMP/podstudio.deb"
    update_old_command
}

fedora() {
    root dnf install -y "$FILES/PodStudio-$VERSION-1.$ARCH.rpm"
    update_old_command
}

arch() {
    [ "$(id -u)" != 0 ] || fail "makepkg doesn't run as root: use your own user"
    has makepkg && has fakeroot || root pacman -S --needed --noconfirm base-devel
    fetch "https://raw.githubusercontent.com/aleixbertranandreu/podstudio/main/packaging/aur/PKGBUILD" "$TMP/PKGBUILD"
    # Piped into sh, the standard input is this script: pacman can't ask there.
    (cd "$TMP" && makepkg -si --noconfirm)
}

appimage() {
    install_command
    fetch "$FILES/PodStudio_${VERSION}_$APPIMAGE_ARCH.AppImage" "$TMP/podstudio-desktop"
    bin=$HOME/.local/bin
    apps=${XDG_DATA_HOME:-$HOME/.local/share}/applications
    mkdir -p "$bin" "$apps"
    install -m755 "$TMP/podstudio-desktop" "$TMP/podstudio" "$bin"
    # Panels for GNOME, Plasma, Cinnamon and others. Versions before 3.1 have none.
    if curl -fsSL --retry 2 -o "$TMP/panels.tar.gz" "$FILES/podstudio-panels.tar.gz" 2>/dev/null; then
        tar -xzf "$TMP/panels.tar.gz" -C "$TMP" share
        cp -R "$TMP/share/." "${XDG_DATA_HOME:-$HOME/.local/share}"
    fi
    cat > "$apps/PodStudio.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=PodStudio
Comment=Battery, noise control and equalizer for AirPods and Beats
Exec="$bin/podstudio" app
Icon=audio-headphones
Categories=AudioVideo;Audio;
EOF
    say "Installed in $bin. It needs FUSE 2 to run; if it doesn't start, look for a"
    say "package called fuse2, libfuse2 or fuse-libs."
}

main() {
    [ "$(uname -s)" = Linux ] || fail "this script is for Linux. Other systems: $REPO/releases"
    ARCH=$(uname -m)
    case $ARCH in
        x86_64) DEB_ARCH=amd64 APPIMAGE_ARCH=amd64 ;;
        aarch64 | arm64) ARCH=aarch64 DEB_ARCH=arm64 APPIMAGE_ARCH=aarch64 ;;
        *) fail "there are only packages for 64-bit PCs and ARM (x86_64 and aarch64)" ;;
    esac
    has curl || fail "curl is missing"
    has tar || fail "tar is missing"

    latest=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$REPO/releases/latest") ||
        fail "couldn't reach GitHub"
    VERSION=${latest##*/v}
    case $VERSION in
        [0-9]*.[0-9]*) ;;
        *) fail "couldn't find the latest version" ;;
    esac
    FILES=$REPO/releases/download/v$VERSION
    TMP=$(mktemp -d)
    trap 'rm -rf "$TMP"' EXIT
    trap 'exit 1' INT TERM

    say "Installing PodStudio $VERSION"
    if [ -e /etc/NIXOS ]; then fail "on NixOS, use the flake: $REPO#nixos"
    elif has rpm-ostree; then appimage
    elif has pacman; then arch
    elif has apt-get; then debian
    elif has dnf; then fedora
    else appimage
    fi

    say ""
    say "Done. Pair your headphones in your Bluetooth settings, then open PodStudio."
    if ! has wpctl && ! has pipewire; then
        say "PipeWire wasn't found: the equalizer and the stereo microphone need it."
    fi
}

# At the end, so that an interrupted download runs nothing.
main
