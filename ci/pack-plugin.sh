#!/bin/sh
# Builds one plugin for release and packs it, with its checksum beside it.
#
#   ci/pack-plugin.sh NAME OUT_DIR [VERSION]
#
# NAME is the plugin's release name: dsd-decoder, equalizer, flac-decoder, mp3-decoder,
# opus-decoder, scenes, spectrum-analyser, tempo-and-pitch or wav-decoder. The package is
# written to OUT_DIR as NAME-<version>.softaux-plugin, where the version is
# the one in the plugin's manifest, and its SHA-256 as the same name with
# .sha256 added, and the plugin's NOTICE, when it has one, as
# NAME-<version>.NOTICE.txt. With VERSION given, the script fails unless the manifest
# has that version: a release's tag must name what it releases.
#
# The same commit gives the same package wherever it is built: the paths of
# this checkout, of Cargo's registry and of the toolchain are kept out of
# the module.
set -eu

name=${1:?usage: ci/pack-plugin.sh NAME OUT_DIR [VERSION]}
out=${2:?usage: ci/pack-plugin.sh NAME OUT_DIR [VERSION]}
expected=${3:-}

# What the compiler is given for the plugin besides: the same as in
# tests/build.rs, so that what is tested is what is released.
flags=
case "$name" in
    dsd-decoder) directory=dsd; package=softaux-dsd-plugin; module=softaux_dsd_plugin; flags=-Ctarget-feature=+simd128 ;;
    equalizer) directory=equalizer; package=softaux-equalizer-plugin; module=softaux_equalizer_plugin ;;
    flac-decoder) directory=flac; package=softaux-flac-plugin; module=softaux_flac_plugin ;;
    mp3-decoder) directory=mp3; package=softaux-mp3-plugin; module=softaux_mp3_plugin ;;
    opus-decoder) directory=opus; package=softaux-opus-plugin; module=softaux_opus_plugin ;;
    scenes) directory=scenes; package=softaux-scenes-plugin; module=softaux_scenes_plugin ;;
    spectrum-analyser) directory=spectrum; package=softaux-spectrum-plugin; module=softaux_spectrum_plugin ;;
    tempo-and-pitch) directory=tempo; package=softaux-tempo-plugin; module=softaux_tempo_plugin; flags=-Ctarget-feature=+simd128 ;;
    wav-decoder) directory=wav; package=softaux-wav-plugin; module=softaux_wav_plugin ;;
    *) echo "$name is not a plugin of this repository" >&2; exit 1 ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
manifest="$directory/plugin/manifest.toml"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$manifest" | head -n 1)
if [ -n "$expected" ] && [ "$expected" != "$version" ]; then
    echo "the release is of version $expected, and $manifest has version $version" >&2
    exit 1
fi

target_dir="$root/target/release-plugins"
cargo_home=${CARGO_HOME:-$HOME/.cargo}
RUSTFLAGS="--remap-path-prefix=$root=. --remap-path-prefix=$cargo_home=cargo --remap-path-prefix=$(rustc --print sysroot)=rust $flags" \
    cargo build --release --locked --target wasm32-unknown-unknown \
    --package "$package" --target-dir "$target_dir"

mkdir -p "$out"
file="$name-$version.softaux-plugin"
cargo run --quiet --locked --package softaux-pack -- \
    "$target_dir/wasm32-unknown-unknown/release/$module.wasm" "$manifest" "$out/$file"
(cd "$out" && sha256sum "$file" > "$file.sha256")
# The licences of what a plugin holds of others' work go out beside it.
if [ -f "$directory/plugin/NOTICE" ]; then
    cp "$directory/plugin/NOTICE" "$out/$name-$version.NOTICE.txt"
fi
echo "$out/$file"
