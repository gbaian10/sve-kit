#!/usr/bin/env bash
# RUSTC_WRAPPER for the CodSpeed build. cargo-codspeed passes -Cdebuginfo=2 to every crate, and
# the bench's fat LTO link with full debug info for the whole program ran out of memory on a
# hosted runner. Line tables keep the symbols and source lines CodSpeed's profiles show.
set -euo pipefail
rustc=$1
shift
args=()
for arg in "$@"; do
  if [[ $arg == -Cdebuginfo=2 ]]; then
    arg=-Cdebuginfo=line-tables-only
  fi
  args+=("$arg")
done
exec "$rustc" "${args[@]}"
