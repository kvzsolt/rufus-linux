#!/bin/bash
# Build and run the rufus write helper as root via pkexec.
#
# Rufus is a single binary. The privileged write helper is the SAME binary,
# re-invoked with `--helper`: that mode reads a serialized JobPlan (JSON)
# from stdin and writes step-by-step progress to stdout. In normal use the
# unprivileged GUI spawns `pkexec <self> --helper` and pipes the plan itself;
# this script is for manual testing — it builds the binary, then runs it in
# helper mode as root with a plan file you supply as the first argument
# (or piped on stdin).
#
#   ./run-helper.sh plan.json        # pipe plan.json into the root helper
#   echo '<plan>' | ./run-helper.sh  # pipe stdin through
set -euo pipefail

CARGO_BIN="$(command -v cargo 2>/dev/null || echo "$HOME/.cargo/bin/cargo")"
if [ ! -x "$CARGO_BIN" ]; then
    echo "Error: cargo not found" >&2
    exit 1
fi

REPO_ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$REPO_ROOT"

echo "Building rufus-linux..." >&2
"$CARGO_BIN" build --bin rufus-linux

RUFUS_LINUX="$REPO_ROOT/target/debug/rufus-linux"

if [ "$#" -ge 1 ]; then
    # Pipe the given plan file into the root helper.
    exec pkexec "$RUFUS_LINUX" --helper < "$1"
else
    # Pipe our own stdin through to the root helper.
    exec pkexec "$RUFUS_LINUX" --helper
fi
