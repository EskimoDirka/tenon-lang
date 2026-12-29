#!/bin/sh
# Try tools/check-commits.py on commits that it must accept and must refuse.
set -eu
tool="$(cd "$(dirname "$0")/.." && pwd)/tools/check-commits.py"
start=$(sed -n 's/^START = "\(.*\)"/\1/p' "$tool")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
git init -q .
git config user.name t
git config user.email t@example.invalid
git config commit.gpgsign false
mkdir src samples
echo 1 >src/a.rs
echo 1 >samples/a.tn
echo 1 >samples/a.tn.log
git add .
git commit -qm base
git tag "$start"
base=$(git rev-parse HEAD)

cases=0
try() { # expected status, description
  cases=$((cases + 1))
  git add -A
  git commit -qm "$2"
  got=0
  "$tool" "$base" >out.txt || got=$?
  if [ "$got" != "$1" ]; then
    echo "wrong verdict for: $2"
    cat out.txt
    exit 1
  fi
  rm out.txt
  git reset -q --hard "$base"
}
echo 2 >src/a.rs
try 0 "trusted code alone"
echo 2 >samples/a.tn
echo 2 >>samples/a.tn.log
try 0 "program alone, log grows"
echo 2 >src/a.rs
echo 2 >samples/a.tn
try 1 "both"
echo 2 >src/a.rs
echo 2 >"samples/ü.tn"
try 1 "both, with a name that git puts in quotes"
echo 2 >samples/tenon.trust
echo 2 >samples/a.tn
try 1 "a new issuer and a program"
echo 2 >src/a.rs
git rm -q samples/a.tn
try 1 "trusted code, and a program removed"
echo 2 >samples/a.tn.log
try 1 "log rewritten"
git rm -q samples/a.tn.log
try 1 "log removed"
echo "check-commits: $cases cases passed"
