#!/bin/sh
# Fetches the IETF FLAC decoder test files into test-files/, which is not
# committed. The tests that use them are skipped by name when the directory
# is absent; see README.md.
#
#   ci/fetch-test-files.sh
#
# The files are those of one commit of the repository below, so every
# machine tests against the same ones.
set -eu

repository=https://github.com/ietf-wg-cellar/flac-test-files
commit=aa7b0c6cf32994c106ae517a08134c28a96ff5b2

root=$(cd "$(dirname "$0")/.." && pwd)
target="$root/test-files"
if [ -f "$target/COMMIT" ] && [ "$(cat "$target/COMMIT")" = "$commit" ]; then
    echo "test-files/ already holds $commit"
    exit 0
fi
rm -rf "$target"
mkdir "$target"
git -C "$target" init --quiet
git -C "$target" fetch --quiet --depth 1 "$repository" "$commit"
git -C "$target" checkout --quiet FETCH_HEAD
rm -rf "$target/.git"
printf '%s\n' "$commit" > "$target/COMMIT"
echo "test-files/ now holds $commit"
