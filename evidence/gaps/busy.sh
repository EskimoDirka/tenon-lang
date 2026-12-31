#!/bin/bash
# Build FILE with each compiler while N other programs keep the processors busy (D135).
# Run: evidence/gaps/busy.sh N FILE TENON...
# On 2026-12-31, 4 processors, N = 28, http_chunk_line of programs/http.tn with the blocks it calls:
#   main before D135: refused after 313 s, "could not decide whether the contract fixes `r`: the step budget ran out"
#   with D135:        proven in 108 s (alone: 16 s)
n=$1; file=$2; shift 2
others=()
trap 'kill "${others[@]}"' EXIT
for _ in $(seq "$n"); do (while :; do :; done) & others+=($!); done
out=$(mktemp -d)
for t in "$@"; do
  from=$(date +%s)
  "$t" build "$file" "$out/x" | grep -o '"id":"[^"]*"\|"level":[^,]*\|"message":"[^"]*"'
  echo "$t: $(( $(date +%s) - from )) s"
done
rm -r "$out"
