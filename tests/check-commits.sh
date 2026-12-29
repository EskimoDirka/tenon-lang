#!/bin/sh
# Try tools/check-commits.py on commits that it must accept and must refuse.
set -eu
tool="$(cd "$(dirname "$0")/.." && pwd)/tools/check-commits.py"
start=$(sed -n 's/^START = ("\([0-9a-f]*\)".*/\1/p' "$tool")
[ ${#start} = 40 ]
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
# A tag with the name of the first commit must not exempt anything.
echo 2 >src/a.rs
echo 2 >samples/a.tn
git add -A
git commit -qm "both, and a tag"
git tag "$start" 2>/dev/null
git tag "$(echo "$start" | cut -c1-7)"
if "$tool" "$base" >/dev/null 2>&1; then
  echo "a tag exempts commits"
  exit 1
fi
cases=$((cases + 1))
# Nor may another history that only the local repository knows.
git reset -q --hard "$base"
echo 2 >src/a.rs
echo 2 >samples/a.tn
git add -A
git commit -qm "both, hidden by a replace ref"
bad=$(git rev-parse HEAD)
git replace "$bad" "$(git commit-tree "$base^{tree}" -p "$base" -m clean)"
if "$tool" "$base" >/dev/null 2>&1; then
  echo "a replace ref hides a commit"
  exit 1
fi
git replace -d "$bad" >/dev/null
git checkout -q "$base" -- samples
git commit -qm "the program as it was"
echo 3 >src/a.rs
git commit -qam "after it"
echo "$(git rev-parse HEAD) $base" >.git/info/grafts
if "$tool" "$base" >/dev/null 2>&1; then
  echo "a graft hides a commit"
  exit 1
fi
rm .git/info/grafts
cases=$((cases + 2))
echo "check-commits: $cases cases passed"
