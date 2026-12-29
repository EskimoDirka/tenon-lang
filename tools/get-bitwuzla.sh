#!/bin/sh
# Fetch the pinned Bitwuzla binary, the second solver of `tenon build`, into tools/bitwuzla.
set -eu
cd "$(dirname "$0")"
sum=d826fd0ea337f30f988657b44ce3e4867fc81f093f54c8b92178093fad3b4cbb
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -sSfL --retry 3 -o "$tmp/b.zip" \
  https://github.com/bitwuzla/bitwuzla/releases/download/0.11.1/Bitwuzla-Linux-x86_64-static.zip
echo "$sum  $tmp/b.zip" | sha256sum -c - >/dev/null
unzip -qoj "$tmp/b.zip" '*/bin/bitwuzla' -d "$tmp"
chmod +x "$tmp/bitwuzla"
mv "$tmp/bitwuzla" bitwuzla
./bitwuzla --version
