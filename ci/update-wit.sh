#!/bin/sh
# Replaces wit/ with the interface files of a checkout of the player, and
# records the player commit they were taken from in wit/PLAYER_COMMIT.
#
#   ci/update-wit.sh PLAYER_CHECKOUT
#
# The files are those of the checkout's HEAD commit, not of its working tree,
# so the recorded commit always holds exactly what was copied.
set -eu

player=${1:?usage: ci/update-wit.sh PLAYER_CHECKOUT}
root=$(cd "$(dirname "$0")/.." && pwd)
commit=$(git -C "$player" rev-parse HEAD)

rm -rf "$root/wit"
mkdir "$root/wit"
git -C "$player" archive "$commit" wit | tar --extract --directory "$root" \
    --exclude 'wit/upstream' --exclude 'wit/README.md'
printf '%s\n' "$commit" > "$root/wit/PLAYER_COMMIT"
echo "wit/ is now that of player commit $commit"
