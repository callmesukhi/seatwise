#!/bin/sh
# Run from a verified Seatwise release archive. No sudo or shell startup edits.
set -eu
cd "$(dirname "$0")"
exec ./seatwise install --welcome
