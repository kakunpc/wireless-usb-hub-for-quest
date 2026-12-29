#!/bin/bash
set -eu
source tests/sources.sh
out=$(mktemp -d)
clang -O3 tests/bench.c "${sources[@]}" -o "$out/bench"
for noise in 0 1; do
    for method in 0 1 2; do "$out/bench" "$method" "$noise"; done
done
