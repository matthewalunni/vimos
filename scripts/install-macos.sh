#!/bin/sh
# Builds Vimos.app, signs it, installs it to ~/Applications, links the CLI and starts
# the daemon at login through a LaunchAgent. Re-run after every change.
set -eu
cd "$(dirname "$0")/.."

IDENTITY="${VIMOS_SIGN_IDENTITY:-Apple Development}"
APP="$HOME/Applications/Vimos.app"
AGENT="$HOME/Library/LaunchAgents/local.vimos.plist"
LOG="$HOME/Library/Logs/vimos.log"
BIN="$HOME/.local/bin/vimos"
DOMAIN="gui/$(id -u)"

cargo build --release -p vimos

STAGE=target/Vimos.app
rm -rf "$STAGE"
mkdir -p "$STAGE/Contents/MacOS"
cp packaging/Info.plist "$STAGE/Contents/Info.plist"
cp target/release/vimos "$STAGE/Contents/MacOS/vimos"
# A stable signing identity keeps the Accessibility permission across rebuilds.
codesign --force --options runtime --sign "$IDENTITY" "$STAGE"

# Stop the old daemon (agent or a manual one) before replacing it.
launchctl bootout "$DOMAIN/local.vimos" 2>/dev/null || true
pkill -f "vimos daemon" 2>/dev/null || true

mkdir -p "$HOME/Applications" "$(dirname "$BIN")" "$(dirname "$AGENT")" "$(dirname "$LOG")"
rm -rf "$APP"
cp -R "$STAGE" "$APP"
ln -sf "$APP/Contents/MacOS/vimos" "$BIN"

sed -e "s|@APP@|$APP|g" -e "s|@LOG@|$LOG|g" packaging/local.vimos.plist.in > "$AGENT"
plutil -lint "$AGENT" >/dev/null
launchctl bootstrap "$DOMAIN" "$AGENT"

echo "Installed $APP (signed: $IDENTITY) and started it at login."
echo "CLI: $BIN → $APP/Contents/MacOS/vimos"
echo "If 'vimos doctor' says permission is missing, allow Vimos in"
echo "System Settings → Privacy & Security → Accessibility."
