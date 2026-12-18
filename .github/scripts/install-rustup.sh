#!/usr/bin/env bash
# Installs rustup in Linux containers from a pinned rustup-init whose SHA-256
# is checked here, instead of running whatever sh.rustup.rs serves today.
# rust-toolchain.toml still selects the Rust toolchain itself.
set -euo pipefail

version=1.29.3
case "$(uname -m)" in
  x86_64) target=x86_64-unknown-linux-gnu; sha256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55 ;;
  aarch64) target=aarch64-unknown-linux-gnu; sha256=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282 ;;
  *) echo "No pinned rustup-init for $(uname -m)" >&2; exit 1 ;;
esac

installer="$(mktemp -d)/rustup-init"
bash "$(dirname "${BASH_SOURCE[0]}")/retry-download.sh" curl --proto '=https' --tlsv1.2 -sSfL --connect-timeout 15 --max-time 120 -o "$installer" \
  "https://static.rust-lang.org/rustup/archive/$version/$target/rustup-init"
echo "$sha256  $installer" | sha256sum -c -
chmod +x "$installer"
"$installer" -y --profile minimal --default-toolchain none
rm -rf "$(dirname "$installer")"
echo "$HOME/.cargo/bin" >> "$GITHUB_PATH"
