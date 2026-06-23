#!/bin/bash
# Run ruffus-helper as root with the correct cargo path
set -e

CARGO_BIN="$(command -v cargo 2>/dev/null || echo "$HOME/.cargo/bin/cargo")"

if [ ! -x "$CARGO_BIN" ]; then
    echo "Error: cargo not found"
    exit 1
fi

cd "$(dirname "$0")"

# Build first, then run the binary as root
echo "Building ruffus-helper..."
"$CARGO_BIN" build --bin ruffus-helper || exit 1

echo "Starting ruffus-helper as root..."
exec sudo "$CARGO_BIN" run --bin ruffus-helper -- "$@"