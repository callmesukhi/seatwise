#!/bin/sh
# Run from a verified Seatwise release archive. No sudo or shell startup edits.
set -eu
cd "$(dirname "$0")"
test -x ./seatwise && test -f REVISION || {
    echo "Run this installer from the extracted release archive." >&2
    exit 1
}
bin="${HOME:?}/.local/bin"
mkdir -p "$bin"
tmp=$(mktemp "$bin/.seatwise.XXXXXX")
trap 'rm -f "$tmp"' EXIT
cp ./seatwise "$tmp"
chmod 755 "$tmp"
"$tmp" --version
if [ -e "$bin/seatwise" ] || [ -L "$bin/seatwise" ]; then
    echo "Existing installation at $bin/seatwise. Move it aside before installing." >&2
    exit 1
fi
ln "$tmp" "$bin/seatwise"
echo "Installed $bin/seatwise"
case ":$PATH:" in
    *":$bin:"*) echo "Run: seatwise" ;;
    *) echo 'Add this to your shell profile: export PATH="$HOME/.local/bin:$PATH"' ;;
esac
