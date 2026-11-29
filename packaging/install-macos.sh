#!/bin/bash
# Install phoga on macOS: download the universal binary, put it in ~/.local/bin and set
# it to start at login. No sudo, no Homebrew, no Rust toolchain.
#
#   curl -fsSL https://github.com/batman1m2001-cyber/phoga/releases/latest/download/install-macos.sh | bash
#
# Pass options through to phoga, e.g. VNI:   ... | bash -s -- --method vni
set -euo pipefail

REPO="batman1m2001-cyber/phoga"
DEST="$HOME/.local/bin"
URL="https://github.com/$REPO/releases/latest/download/phoga-macos-universal.tar.gz"

[ "$(uname -s)" = "Darwin" ] || { echo "This installer is for macOS."; exit 1; }

mkdir -p "$DEST"
echo "Downloading phoga…"
curl -fsSL "$URL" | tar -xz -C "$DEST"
chmod +x "$DEST/phoga"
# Downloads made by curl are not quarantined, but clear the flag in case this file came
# from a browser, or Gatekeeper will refuse to run it.
xattr -d com.apple.quarantine "$DEST/phoga" 2>/dev/null || true

"$DEST/phoga" install "$@"

cat <<MSG

phoga is installed at $DEST/phoga.

One step is left, and only you can do it. macOS has just opened System Settings →
Privacy & Security → Accessibility: switch phoga on there. That is the only permission
phoga needs, and it starts typing Vietnamese as soon as it has it.

A V appears in the menu bar (E when Vietnamese is off). Click it for the settings.

  Control+Shift   turn Vietnamese on and off
  Esc             give back the raw keys of the word just typed

To remove it:
  launchctl unload ~/Library/LaunchAgents/io.github.batman1m2001-cyber.phoga.plist
  rm ~/Library/LaunchAgents/io.github.batman1m2001-cyber.phoga.plist "$DEST/phoga"
MSG
