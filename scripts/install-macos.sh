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
mkdir -p "$STAGE/Contents/MacOS" "$STAGE/Contents/Resources"
cp packaging/Info.plist "$STAGE/Contents/Info.plist"
cp target/release/vimos "$STAGE/Contents/MacOS/vimos"
cp packaging/AppIcon.icns "$STAGE/Contents/Resources/AppIcon.icns"
# Menu bar icon (a template image: macOS tints it for light and dark menu bars).
cp packaging/menubar.png packaging/menubar@2x.png "$STAGE/Contents/Resources/"
# A stable signing identity keeps the Accessibility permission across rebuilds.
codesign --force --options runtime --sign "$IDENTITY" "$STAGE"

# Stop the old daemon (agent or a manual one) before replacing it.
launchctl bootout "$DOMAIN/local.vimos" 2>/dev/null || true
# Only real daemons: argv is exactly "<path>/vimos daemon".
pkill -f '^[^ ]*/vimos daemon$' 2>/dev/null || true
for _ in 1 2 3 4 5 6 7 8 9 10; do
    launchctl print "$DOMAIN/local.vimos" >/dev/null 2>&1 || break
    sleep 0.5
done

mkdir -p "$HOME/Applications" "$(dirname "$BIN")" "$(dirname "$AGENT")" "$(dirname "$LOG")"
rm -rf "$APP"
cp -R "$STAGE" "$APP"
ln -sf "$APP/Contents/MacOS/vimos" "$BIN"

sed -e "s|@APP@|$APP|g" -e "s|@LOG@|$LOG|g" packaging/local.vimos.plist.in > "$AGENT"
plutil -lint "$AGENT" >/dev/null
# bootstrap can briefly fail with an I/O error while the old job is torn down.
for attempt in 1 2 3 4 5; do
    launchctl bootstrap "$DOMAIN" "$AGENT" 2>/dev/null && break
    [ "$attempt" = 5 ] && { echo "launchctl bootstrap failed; run: launchctl bootstrap $DOMAIN $AGENT" >&2; exit 1; }
    sleep 1
done

# vimos has its own hotkeys now; old bindings in a hotkey tool would run a mode twice.
warn_old_bindings() {
    for f in "$HOME/.aerospace.toml" "$HOME/.skhdrc"; do
        [ -f "$f" ] || continue
        if grep -qF -e 'vimos ' -e '/vimos' "$f" 2>/dev/null; then
            echo "vimos now has its own hotkeys (Option-; ' . / v). Remove the vimos bindings from $f, or clear the vimos hotkeys in Settings, so one key doesn't run a mode twice."
        fi
    done
    return 0
}

echo "Installed $APP (signed: $IDENTITY) and started it at login."
echo "CLI: $BIN → $APP/Contents/MacOS/vimos"
echo "If 'vimos doctor' says permission is missing, allow Vimos in"
echo "System Settings → Privacy & Security → Accessibility."
warn_old_bindings
