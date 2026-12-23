#!/bin/bash
set -euo pipefail

BIN="${1:-}"
if [ -z "$BIN" ] || [ ! -f "$BIN" ]; then
  echo "Usage: $0 /path/to/doukutsu-rs/target/release/doukutsu-rs" >&2
  exit 1
fi

GAME="${STEAM_GAME_DIR:-$HOME/Library/Application Support/Steam/steamapps/common/Cave Story+}"
APP="$GAME/Cave Story+.app"
STEAM_CLIENT="$HOME/Library/Application Support/Steam/Steam.AppBundle/Steam/Contents/MacOS/Frameworks/Steam Helper.app/Contents/MacOS/libsteam_api.dylib"

if [ ! -d "$APP/Contents/MacOS" ]; then
  echo "Cave Story+ not found at $APP (switch to the legacy beta in Steam first)." >&2
  exit 1
fi
if [ ! -f "$STEAM_CLIENT" ]; then
  echo "Steam client libsteam_api.dylib not found at $STEAM_CLIENT" >&2
  exit 1
fi

EXE="$APP/Contents/MacOS/Cave Story+"
BAK="$APP/Contents/MacOS/Cave Story+.i386.bak"

if [ ! -f "$BAK" ]; then
  cp "$EXE" "$BAK"
  echo "Backed up original launcher to $BAK"
fi

TMP="$APP/Contents/MacOS/.Cave Story+.new"
cp "$BIN" "$TMP"
chmod +x "$TMP"
mv -f "$TMP" "$EXE"

cp "$STEAM_CLIENT" "$APP/Contents/MacOS/libsteam_api.dylib"
printf '200900' > "$APP/Contents/MacOS/steam_appid.txt"

xattr -cr "$APP"
codesign --force --deep -s - "$APP" >/dev/null 2>&1 || true

echo "Installed. Launch Cave Story+ from Steam."
