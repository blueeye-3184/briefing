#!/usr/bin/env bash
set -euo pipefail
script="$PWD/.github/scripts/bundle.mjs"
work=$(mktemp -d)
cd "$work"
export BUNDLE_KEY=$(node -p 'require("crypto").randomBytes(32).toString("hex")')
printf 'test' > ready.tar
node "$script" seal 2026-12-30
printf 'other' > ready.tar
if node "$script" open 2026-12-31 2>/dev/null; then exit 1; fi
test "$(cat ready.tar)" = other
node "$script" open 2026-12-30
test "$(cat ready.tar)" = test
printf 'tamper' >> ready.enc
if node "$script" open 2026-12-30 2>/dev/null; then exit 1; fi
rm ready.enc ready.tar
cd ..
rmdir "$work"
