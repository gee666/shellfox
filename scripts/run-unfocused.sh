#!/bin/sh
# Unix side of scripts/run-unfocused.ps1. On Linux with xvfb-run, windows open
# on a virtual X display instead of yours; otherwise the command runs as is.
# macOS has no hidden desktop.
# Usage: scripts/run-unfocused.sh -- cargo test -p shellfox-desktop
[ "$1" = "--" ] && shift
[ "$#" -gt 0 ] || { echo "Usage: run-unfocused.sh -- <command> [arguments...]" >&2; exit 2; }
if [ "$(uname -s)" = Linux ] && command -v xvfb-run >/dev/null 2>&1; then
  exec env -u WAYLAND_DISPLAY xvfb-run -a "$@"
fi
exec "$@"
