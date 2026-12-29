#!/bin/bash
set -eu
out=$(mktemp -d)
javac -encoding UTF-8 -d "$out" app/src/main/java/com/questusbip/Policy.java tests/PolicyTest.java
java -ea -cp "$out" com.questusbip.PolicyTest
source tests/sources.sh
clang -g -Wall -pthread -fsanitize=address,undefined -fno-sanitize-recover=all tests/native.c "${sources[@]}" -o "$out/native"
"$out/native"
if command -v cargo >/dev/null; then
    Q_FIXTURE="$out/native" cargo test --locked --release --manifest-path relay/Cargo.toml -- --include-ignored
fi
