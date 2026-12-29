#!/bin/sh
# Try tools/check-trust.py on changes that it must accept and must refuse. usage: check-trust.sh TENON
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
tool="$root/tools/check-trust.py"
tenon="$(realpath "$1")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/keys" "$tmp/repo"
cd "$tmp/repo"
git init -q .
git config user.name t
git config user.email t@example.invalid
git config commit.gpgsign false

field() { sed 's/.*"'"$1"'":"\([^"]*\)".*/\1/'; }
key() { # name, issuer file
  p=$("$tenon" key new "$tmp/keys/$1" | field public)
  c=$("$tenon" key issue "$tmp/keys/$2" "$1" "$p" | field cert)
  "$tenon" key accept "$tmp/keys/$1" "$1" "$c" "$(cat "$tmp/keys/$2.pub")" >/dev/null
}
"$tenon" key new "$tmp/keys/issuer" | field public >"$tmp/keys/issuer.pub"
"$tenon" key new "$tmp/keys/other" | field public >"$tmp/keys/other.pub"
key ann issuer
key bob issuer
key eve other

mkdir src programs
echo 1 >src/main.rs
cp "$tmp/keys/issuer.pub" programs/tenon.trust
sed 's/block copy/block keep/' "$root/samples/copy.tn" | "$tenon" edit programs/old.tn keep --id "$tmp/keys/ann" --base new >/dev/null
git add .
git commit -qm base
base=$(git rev-parse HEAD)

cases=0
try() { # expected status, description
  git add -A
  git commit -q --allow-empty -m "$2"
  got=0
  "$tool" check "$base" HEAD "$tenon" >"$tmp/out" || got=$?
  if [ "$got" != "$1" ]; then
    echo "wrong verdict for: $2"
    cat "$tmp/out"
    exit 1
  fi
  git reset -q --hard "$base"
  git clean -qfd
  cases=$((cases + 1))
}
change() { echo 2 >>src/main.rs && git add -A && git commit -qm change && "$tool" print; }
review() { "$tenon" trusted programs/trusted.log "$@" --why x >/dev/null; }

echo 2 >notes.md
try 0 "nothing that is trusted"
change >/dev/null
try 1 "trusted code without a review"
p=$(change)
review propose "$p" --id "$tmp/keys/ann"
try 1 "proposed, not approved"
p=$(change)
review propose "$p" --id "$tmp/keys/ann"
review approve "$p" --id "$tmp/keys/ann" || true
try 1 "approved by its author"
p=$(change)
review propose "$p" --id "$tmp/keys/ann"
review approve "$p" --id "$tmp/keys/bob"
try 0 "approved by another agent"
p=$(change)
review propose "$p" --id "$tmp/keys/ann"
review approve "$p" --id "$tmp/keys/bob"
echo 3 >>src/main.rs
try 1 "changed again after the review"
cp "$tmp/keys/other.pub" programs/tenon.trust
try 1 "another issuer"
p=$(change)
cp "$tmp/keys/other.pub" programs/tenon.trust
rm programs/old.tn*
review propose "$p" --id "$tmp/keys/eve"
try 1 "another issuer, with a review of its own"
cp "$root/samples/fill.tn" programs/new.tn
try 1 "a program without a log"
sed 's/block copy/block keep/' "$root/samples/copy.tn" >programs/new.tn
"$tenon" edit programs/new.tn copy --id "$tmp/keys/ann" --base new <"$root/samples/copy.tn" >/dev/null
try 1 "a block from before the log began"
"$tenon" edit "$tmp/free.tn" copy --as ann --base new <"$root/samples/copy.tn" >/dev/null
mv "$tmp/free.tn" programs/new.tn && mv "$tmp/free.tn.log" programs/new.tn.log
try 1 "a program whose log is not signed"
"$tenon" edit programs/new.tn copy --id "$tmp/keys/ann" --base new <"$root/samples/copy.tn" >/dev/null
try 0 "a new program with a signed log"
rm programs/old.tn.log
try 1 "a log removed"
rm programs/old.tn programs/old.tn.log
"$tenon" edit programs/old.tn keep --id "$tmp/keys/bob" --base new >/dev/null <<X
$(sed 's/block copy/block keep/' "$root/samples/copy.tn")
X
try 1 "a log started again"
mkdir -p tools && echo x >tools/get-z3.sh
try 1 "another way to fetch the solver"
mkdir -p programs/sub && echo garbage >programs/sub/x.tn
echo '{"do":"trust","by":"-"}' >programs/sub/x.tn.log
try 1 "a program in a folder below, which nobody builds"
echo garbage >programs/.x.tn && cp programs/old.tn.log programs/.x.tn.log
try 1 "a program that the shell does not list"
ln -s ../tests/p.tn programs/p.tn && cp programs/old.tn.log programs/p.tn.log
try 1 "a program that is a link"
mkdir -p tests && ln -s ../README.md tests/link
try 1 "a link anywhere"
mkdir -p .github && echo a >.github/a.yml && echo b >.github/b.yml && git add -A && git commit -qm files
both=$("$tool" print)
b=$(sha256sum <.github/b.yml | cut -d' ' -f1)
rm .github/b.yml
mkdir ".github/a.yml
100644 $b .github"
mv .github/a.yml ".github/a.yml
100644 $b .github/b.yml"
git add -A && git commit -qm one
if [ "$("$tool" print)" = "$both" ]; then echo "two files and one share a fingerprint" && exit 1; fi
git reset -q --hard "$base"
mkdir -p tests && echo x >"tests/odd
name"
try 1 "a name with a line break"
echo x >programs/x.txt
try 1 "something that is no program"
# The reviewer of this check found the rest (pull request 13).
for f in build.rs .cargo/config.toml .gitattributes rust-toolchain.toml src2/x.md; do
  mkdir -p "$(dirname "$f")" && echo x >"$f"
  try 1 "a file that a build may read: $f"
done
for f in evidence/x.py tests/x.rs README.md; do
  mkdir -p "$(dirname "$f")" && echo x >"$f"
  try 0 "a file that no build of the program reads: $f"
done
while p=$(change); do case $p in [a-f]*) break ;; esac; done
sed "s/block copy/block $p/" "$root/samples/copy.tn" | "$tenon" edit programs/trusted "$p" --id "$tmp/keys/ann" --base new >/dev/null
rm programs/trusted
try 1 "the fingerprint added as a program, without a second agent"
p=$(change)
review propose "$p" --id "$tmp/keys/ann"
review approve "$p" --id "$tmp/keys/bob"
git add -A && git commit -qm "version 2"
two=$(git rev-parse HEAD)
echo 3 >src/main.rs && git add -A && git commit -qm "version 3"
p=$("$tool" print)
review propose "$p" --id "$tmp/keys/bob"
review approve "$p" --id "$tmp/keys/ann"
git add -A && git commit -qm "version 3, approved"
old=$base
base=$(git rev-parse HEAD)
git checkout -q "$two" src
try 1 "back to an older version that was approved once"
git checkout -q "$two" src
review propose "$("$tool" print "$two")" --id "$tmp/keys/ann"
review approve "$("$tool" print "$two")" --id "$tmp/keys/bob"
try 0 "back to it, approved again"
git reset -q --hard "$old"
cp programs/tenon.trust "$tmp/first.trust"
# Ron has allowed a new issuer. Whoever has the old one's key can still certify, but nothing new counts.
cat "$tmp/keys/other.pub" >>programs/tenon.trust
git add -A && git commit -qm "another issuer, allowed"
base=$(git rev-parse HEAD)
"$tenon" edit programs/new.tn copy --id "$tmp/keys/eve" --base new <"$root/samples/copy.tn" >/dev/null
try 0 "a new log under the new issuer"
cp programs/tenon.trust "$tmp/both.trust" && cp "$tmp/first.trust" programs/tenon.trust
"$tenon" edit programs/new.tn copy --id "$tmp/keys/ann" --base new <"$root/samples/copy.tn" >/dev/null
cp "$tmp/both.trust" programs/tenon.trust
try 1 "a new log under the old issuer"
cp "$tmp/first.trust" programs/tenon.trust
"$tenon" edit programs/old.tn copy --id "$tmp/keys/bob" --base new <"$root/samples/copy.tn" >/dev/null
cp "$tmp/both.trust" programs/tenon.trust
try 1 "a new line under the old issuer"
# One key under two names, which `tenon key issue` would refuse.
rm -f "$tmp/keys/other.issued"
for n in twin twin2; do
  sed 's/"name":"[^"]*","cert":"[^"]*"/"name":"","cert":""/' "$tmp/keys/ann" >"$tmp/keys/$n"
  chmod 600 "$tmp/keys/$n"
  c=$("$tenon" key issue "$tmp/keys/other" "$n" "$(grep -o '"key":"[^"]*","cert' programs/old.tn.log | head -1 | cut -d'"' -f4)" | field cert)
  "$tenon" key accept "$tmp/keys/$n" "$n" "$c" "$(cat "$tmp/keys/other.pub")" >/dev/null
  rm "$tmp/keys/other.issued"
  "$tenon" edit "programs/$n.tn" copy --id "$tmp/keys/$n" --base new <"$root/samples/copy.tn" >/dev/null
done
try 1 "one key signs under two names in two logs"
git reset -q --hard "$old"
echo moved >README.md && git add -A && git commit -qm "the base moves on"
base=$(git rev-parse HEAD)
git reset -q --hard "$old"
echo 4 >>src/main.rs && git add -A && git commit -qm change
review propose "$("$tool" print)" --id "$tmp/keys/ann"
review approve "$("$tool" print)" --id "$tmp/keys/bob"
try 1 "approved, but made before the base moved on"
echo "check-trust: $cases cases passed"
