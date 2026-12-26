#!/bin/sh
# Installs Apex Rally for the current user (no sudo needed):
#   game      ~/.local/share/apex-rally   (saves, settings and updates live here too)
#   menu      Games > Apex Rally
#   command   apex-rally
# Run again to reinstall. "./install.sh --uninstall" removes it.
set -e
SRC="$(cd "$(dirname "$0")" && pwd)"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
DEST="$DATA/apex-rally"
DESKTOP="$DATA/applications/apex-rally.desktop"
BIN="$HOME/.local/bin/apex-rally"

if [ "$1" = "--uninstall" ]; then
    rm -rf "$DEST" "$DESKTOP" "$BIN"
    echo "Apex Rally removed."
    exit 0
fi

if [ ! -f "$SRC/apex" ]; then
    echo "Run this from the extracted apex folder (it should hold 'apex' and 'assets')." >&2
    exit 1
fi

mkdir -p "$DEST" "$DATA/applications" "$HOME/.local/bin"
# keep saves and settings, replace the game and its assets
rm -rf "$DEST/assets" "$DEST/update"
cp "$SRC/apex" "$DEST/apex.new" && chmod 755 "$DEST/apex.new" && mv -f "$DEST/apex.new" "$DEST/apex"
cp -r "$SRC/assets" "$DEST/assets"
cp "$SRC/install.sh" "$DEST/install.sh"
[ -f "$SRC/icon.png" ] && cp "$SRC/icon.png" "$DEST/icon.png"

cat > "$DESKTOP" <<DESK
[Desktop Entry]
Type=Application
Name=The Last Delivery
Comment=Rally driving
Exec="$DEST/apex"
Path=$DEST
Icon=$( [ -f "$DEST/icon.png" ] && echo "$DEST/icon.png" || echo applications-games )
Terminal=false
Categories=Game;
DESK
chmod 644 "$DESKTOP"
ln -sf "$DEST/apex" "$BIN"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DATA/applications" >/dev/null 2>&1 || true

echo "Apex Rally installed. Start it from the menu (Games > Apex Rally) or run: apex-rally"
