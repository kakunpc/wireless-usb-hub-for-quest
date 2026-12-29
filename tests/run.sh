#!/bin/bash
set -eu
out=$(mktemp -d)
javac -d "$out" app/src/main/java/com/questusbip/Policy.java tests/PolicyTest.java
java -ea -cp "$out" com.questusbip.PolicyTest
clang -g -Wall -pthread -fsanitize=address,undefined -fno-sanitize-recover=all tests/native.c -o "$out/native"
"$out/native"
