#!/bin/sh
# Fetch the pinned Z3 binary from the z3-solver wheel on PyPI into tools/z3.
set -eu
cd "$(dirname "$0")"
sum=fd14a8733748c4e5a6f8aa458ab592753436c97ee0900a17bcfd6f618bc7d060
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
python3 -m pip download --quiet --no-deps --only-binary=:all: \
  --platform manylinux_2_27_x86_64 -d "$tmp" z3-solver==5.5.0.0
whl=$(ls "$tmp"/*.whl)
echo "$sum  $whl" | sha256sum -c - >/dev/null
unzip -qoj "$whl" '*/data/bin/z3' -d "$tmp"
chmod +x "$tmp/z3"
mv "$tmp/z3" z3
./z3 --version
