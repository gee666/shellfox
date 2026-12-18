#!/usr/bin/env bash
# Only for idempotent dependency downloads, never builds or test commands.
set -euo pipefail
for delay in 5 15; do
  if "$@"; then exit 0; fi
  echo "::warning::$1 download failed; retrying in ${delay}s" >&2
  sleep "$delay"
done
exec "$@"
