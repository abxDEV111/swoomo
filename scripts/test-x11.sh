#!/usr/bin/env bash
# Runs the X11 tests on an invisible desktop. They move its pointer, not yours.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --no-run -q -p swoomo-capture --test x11
scripts/x11-box.sh cargo test -q -p swoomo-capture --test x11 -- --ignored --nocapture
