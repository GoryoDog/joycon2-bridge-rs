#!/usr/bin/env sh
set -eu

# AEL is a development/CI dependency, never an application runtime dependency.
# AEL_BIN may select an existing installation; no download or spec acceptance occurs.
AEL_BIN="${AEL_BIN:-ael}"
actual_version="$("$AEL_BIN" --version)"
if [ "$actual_version" != "ael 0.2.0" ]; then
    printf '%s\n' "Expected ael 0.2.0, found: $actual_version" >&2
    exit 1
fi

exec "$AEL_BIN" check --strict --depth --no-daemon
