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
echo '["trusted", log]' >src/main.rs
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
  "$tool" check "$base" HEAD "$tenon" "$tenon" >"$tmp/out" || got=$?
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
echo "check-trust: $cases cases passed"
