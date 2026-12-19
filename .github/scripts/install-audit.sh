#!/usr/bin/env bash
# RustSec release checksums, pinned alongside the version in rust-package-security.mjs.
set -euo pipefail
version=0.22.2
target=$(node --input-type=module -e "import { nativeTarget } from './scripts/rust-package-common.mjs'; console.log(nativeTarget())")
ext=tgz
case "$target" in
  # RustSec's x64 GNU executable requires glibc 2.39. Our container has 2.31.
  x86_64-unknown-linux-gnu) target=x86_64-unknown-linux-musl; sha=7fb9497f8594b389e5fce5ef9b92db08432996895b2e0c5a0167a69ed445c428 ;;
  aarch64-unknown-linux-gnu) sha=c6603814ddaa45e51263dafd31c0ac98808f688d26f7395804f9670b0fd599dd ;;
  x86_64-apple-darwin) sha=847831323de932155b226ab60ee4a180e13e5d007a019f0d4b7b4d89a6de2ab2 ;;
  aarch64-apple-darwin) sha=ec7ca4263769593df4d909be85b94a6b79efa2897be5d2bb8ebd516e823175af ;;
  x86_64-pc-windows-msvc) ext=zip; sha=0a7316540862c13d954f648917ceacca593747baed6eec180fafa590be2710ab ;;
  aarch64-pc-windows-msvc) sha='' ;; # No upstream binary.
  *) echo "Unsupported audit host: $target" >&2; exit 1 ;;
esac

mkdir -p tmp
tools=$(mktemp -d tmp/audit-tools-XXXXXX)
mkdir "$tools/bin"
name="cargo-audit-$target-v$version"
url="https://github.com/rustsec/rustsec/releases/download/cargo-audit/v$version/$name.$ext"
archive="$tools/$name.$ext"
if [[ -n "$sha" ]] && bash .github/scripts/retry-download.sh curl --proto '=https' --connect-timeout 15 --max-time 90 -fsSL -o "$archive" "$url"; then
  node --input-type=module -e "import { fileHash } from './scripts/rust-package-common.mjs';
    if (fileHash(process.argv[1]) !== process.argv[2]) throw Error('cargo-audit checksum mismatch')" "$archive" "$sha"
  if [[ "$ext" == zip ]]; then
    # Git Bash has no unzip; Windows' own bsdtar reads zip archives.
    "$(cygpath "$SYSTEMROOT")/System32/tar.exe" -xf "$archive" -C "$tools" "$name/cargo-audit.exe"
    mv "$tools/$name/cargo-audit.exe" "$tools/bin/"
  else
    tar -xzf "$archive" -C "$tools/bin" --strip-components=1 "$name/cargo-audit"
  fi
else
  # Ubuntu 20.04's GCC fails aws-lc-sys's memcmp compiler check.
  if [[ "$RUNNER_OS" == Linux ]]; then export CC=clang CXX=clang++; fi
  cargo install cargo-audit --locked --version "$version" --root "$tools" --target-dir tmp/rust-package-audit-build
fi
PATH="$PWD/$tools/bin:$PATH" cargo audit --version
node -e "console.log(require('node:path').resolve(process.argv[1]))" "$tools/bin" >> "$GITHUB_PATH"
