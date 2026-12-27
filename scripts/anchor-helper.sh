#!/bin/sh
# Install or remove the anchor helper phrone-anchord (specs/D2a R9,
# decision 069). Owner-run with the admin password:
#
#   cargo build --release -p phrone-anchor
#   sudo scripts/anchor-helper.sh install
#   sudo scripts/anchor-helper.sh uninstall
#
# install: copies target/release/phrone-anchord to
# /Library/PrivilegedHelperTools/ (root:wheel 0755), writes the launchd
# plist (the text of `phrone-anchord --print-plist --owner-uid $SUDO_UID`) to
# /Library/LaunchDaemons/dev.phrone.anchor.plist (root:wheel 0644) and
# loads it. Running it again replaces the old copy (idempotent).
# uninstall: unloads the helper and removes the binary and the plist. The
# anchor log is kept (it is append-only and never cleaned); its path is
# printed.
#
# Review M2: the built binary is in the owner's repo, which an agent with
# the owner's uid can write. The script never runs it (the plist is written
# here), and prints the SHA-256 of what it installs so the
# owner can compare it with a build they trust (threat model T19).
set -eu

LABEL=dev.phrone.anchor
HELPER=/Library/PrivilegedHelperTools/phrone-anchord
PLIST=/Library/LaunchDaemons/$LABEL.plist
LOG="/Library/Application Support/Phrone/anchors/anchors.log"

die() { echo "anchor-helper: $*" >&2; exit 1; }

[ "$(uname -s)" = Darwin ] || die "macOS only for now (decision 069 §5)"
[ "$(id -u)" = 0 ] || die "run it with sudo (it writes to /Library)"

case "${1:-}" in
  install)
    uid=${SUDO_UID:-}
    [ -n "$uid" ] && [ "$uid" != 0 ] || die "run it with sudo from the owner's account (SUDO_UID is the owner)"
    here=$(cd "$(dirname "$0")/.." && pwd)
    built="$here/target/release/phrone-anchord"
    [ -x "$built" ] || die "$built not found: cargo build --release -p phrone-anchor first"
    # An older copy goes first, so the new one starts clean.
    launchctl bootout "system/$LABEL" 2>/dev/null || true
    install -d -o root -g wheel -m 0755 /Library/PrivilegedHelperTools
    install -o root -g wheel -m 0755 "$built" "$HELPER"
    case "$uid" in *[!0-9]*) die "SUDO_UID is not a number" ;; esac
    tmp=$(mktemp)
    # Written here, never by running the built binary (review M2); the
    # same text as `phrone-anchord --print-plist` (anchor::plist::render).
    cat > "$tmp" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>$LABEL</string>
    <key>Program</key>
    <string>$HELPER</string>
    <key>ProgramArguments</key>
    <array>
        <string>$HELPER</string>
        <string>--owner-uid</string>
        <string>$uid</string>
        <string>--socket</string>
        <string>/var/run/phrone-anchor.sock</string>
        <string>--log</string>
        <string>$LOG</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
PLIST
    install -o root -g wheel -m 0644 "$tmp" "$PLIST"
    rm -f "$tmp"
    launchctl bootstrap system "$PLIST"
    echo "anchor-helper: installed for uid $uid; log: $LOG"
    echo "anchor-helper: installed binary SHA-256: $(shasum -a 256 "$HELPER" | cut -d' ' -f1)"
    echo "anchor-helper: compare it with a build you trust (for example a fresh clone): an agent could have replaced target/release/phrone-anchord before this ran"
    ;;
  uninstall)
    launchctl bootout "system/$LABEL" 2>/dev/null || true
    rm -f "$HELPER" "$PLIST"
    echo "anchor-helper: removed; the log is kept: $LOG"
    ;;
  *)
    die "usage: sudo scripts/anchor-helper.sh install|uninstall"
    ;;
esac
