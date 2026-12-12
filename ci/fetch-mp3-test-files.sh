#!/bin/sh
# Fetches the MPEG audio conformance streams into mp3-test-files/, which is
# not committed. The tests that use them are ignored unless asked for; see
# README.md.
#
#   ci/fetch-mp3-test-files.sh
#
# They are the `vectors` directory of the minimp3 decoder's repository, at
# one commit, so every machine tests against the same ones: each stream
# (.bit) with the reference decoder's audio for it (.pcm, 16 bits). Only the
# Layer III ones are kept.
set -eu

repository=https://github.com/lieff/minimp3
commit=6f07938df2190ea8b16962af5fae8bdea3a2d5f3

root=$(cd "$(dirname "$0")/.." && pwd)
target="$root/mp3-test-files"
if [ -f "$target/COMMIT" ] && [ "$(cat "$target/COMMIT")" = "$commit" ]; then
    echo "mp3-test-files/ already holds $commit"
    exit 0
fi
rm -rf "$target"
mkdir "$target"
checkout=$(mktemp -d)
trap 'rm -rf "$checkout"' EXIT
git -C "$checkout" init --quiet
git -C "$checkout" fetch --quiet --depth 1 "$repository" "$commit"
git -C "$checkout" checkout --quiet FETCH_HEAD
cp "$checkout"/vectors/l3-* "$checkout"/vectors/M2L3_* "$target"/
printf '%s\n' "$commit" > "$target/COMMIT"
echo "mp3-test-files/ now holds $commit"
