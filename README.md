# Softaux Audio Player plugins

The plugins that ship with the [Softaux Audio Player](https://github.com/GeirGrusom/SoftauxAudioPlayer).
They are built here, apart from the player, and released as plugin packages.
The player's build downloads a released package and bundles it; it does not
build plugins.

| Plugin | State |
| --- | --- |
| FLAC decoder | Decodes, seeks to an exact sample, reads tags and cover art, and plays through damage. Released as `flac-decoder-v2.0.0` |
| MP3 decoder | Decodes MPEG-1, MPEG-2 and MPEG-2.5 Layer III, cuts the silence an encoder adds so that albums play without gaps, and reads ID3 tags and cover art. Seeks to an exact sample, except far into a part of a long file that has not been played, where it goes to a place worked out from the file's size. Released as `mp3-decoder-v2.0.0` |
| Opus decoder | Plays Opus in Ogg files: mono, stereo and surround of up to eight channels, at the exact length, so that albums play without gaps. Seeks to an exact frame, reads tags and cover art, gives Opus's own loudness tags as ReplayGain, and plays through damage. Of a file of several streams one after another it plays the first. Not released yet: to be `opus-decoder-v2.0.0` |
| DSD decoder | Plays DSD recordings in DSF files, DSD64 to DSD512, as PCM: the bits are low-pass filtered and brought to 88.2 kHz, or to 176.4 or 352.8 kHz by its one setting, with no gain, so that DSD plays 6 dB below a CD of the same music. Seeks to an exact frame, and reads the ID3 tag and cover art. Not released yet |
| WAV decoder | Plays uncompressed WAV files: 8, 16, 24 and 32-bit whole numbers and 32 and 64-bit float, with the plain and the extensible header, of up to eight channels. Seeks to an exact frame, reads the tags of a `LIST` chunk and of an ID3 chunk, and cover art, and plays a file whose length was never written, or that was cut short, to its real end. Compressed audio in a WAV file, the telephone formats A-law and µ-law, and files of more than 4 GB (RF64) are not played. Not released yet: to be `wav-decoder-v2.0.0` |
| Equalizer | A DSP effect: a graphic equalizer of ten bands an octave apart and a pre-amplifier, with ten presets. Released as `equalizer-v2.0.0` |
| Scenes | A visualizer: scenes that move with the music. The first is a bunch of glowing tentacles that grow from one point and sway with what plays. Not released yet |
| Spectrum analyser | A visualizer: how loud the music is at each pitch, as bars, a line, a heat map or a turning grid of points, by its one setting. Released as `spectrum-analyser-v2.0.0` |
| Tempo and pitch | A DSP effect: changes the tempo of what plays without changing its pitch, and its pitch without changing its tempo. A phase vocoder. Released as `tempo-and-pitch-v2.0.0` |

Version 2.0.0 of every plugin is for version 2.0 of the player's plugin
interface, in which an effect says how many frames it read of those it was
given. The releases before it, 0.1.0, are for interface 0.1 and are not
loaded by a player of version 2.

Everything is licensed under GPL-3.0-only, like the player. See `LICENSE`.

## Layout

| Path | What it is |
| --- | --- |
| `wit/` | A copy of the player's plugin interface. See below |
| `flac/decoder/` | `softaux-flac`: the FLAC decoder as a plain Rust library, written from RFC 9639, with no dependencies. Builds and is tested natively |
| `flac/plugin/` | The FLAC plugin: the decoder contract over the library, and its `manifest.toml` |
| `mp3/decoder/` | `softaux-mp3`: what the player needs of an MP3 file around its decoding: whether a file is MP3, its ID3 tags and pictures, its format and its length, playing it without what the encoder added, and seeking. The decoding of an MP3 frame is the [`nanomp3`](https://crates.io/crates/nanomp3) crate's, a port of minimp3 to safe Rust (MIT or Apache-2.0), which with `opuscule` below is all this repository takes of codecs from others. Builds and is tested natively |
| `mp3/plugin/` | The MP3 plugin: the decoder contract over the library, and its `manifest.toml` |
| `opus/decoder/` | `softaux-opus`: what the player needs of an Opus file around its decoding: whether a file is Opus, its format and its exact length, its tags and pictures, playing it without what the encoder added, with the header's gain applied and surround channels in the player's order, and seeking to the frame. The decoding of an Opus packet is the [`opuscule`](https://crates.io/crates/opuscule) crate's, a translation of the reference decoder to safe Rust (MPL-2.0, and the reference decoder's BSD licence). Builds and is tested natively |
| `opus/plugin/` | The Opus plugin: the decoder contract over the library, its `manifest.toml`, `works.toml`, which names the reference decoder `opuscule` was translated from for the package's credits, and `NOTICE`, the licences of both, which a release holds beside the package |
| `dsd/decoder/` | `softaux-dsd`: the DSF file, written from Sony's specification, and the conversion of DSD to PCM: a first filter that takes the bits a byte at a time through tables, and filters that halve the rate after it, all worked out from what is asked of them when a file is opened. A plain Rust library whose one dependency is the ID3 reader. Builds and is tested natively |
| `dsd/plugin/` | The DSD plugin: the decoder contract over the library, and its `manifest.toml`. Built with WebAssembly's vector instructions (`simd128`), by `ci/pack-plugin.sh` and by the tests alike |
| `dsd/testing/` | `softaux-dsd-testing`: what the DSD tests make their files with, a sigma-delta modulator and a DSF writer. Not part of any plugin |
| `wav/decoder/` | `softaux-wav`: the WAV file, its chunks and its format, the samples turned into 32-bit float, and its tags. A plain Rust library whose one dependency is the ID3 reader. Builds and is tested natively |
| `wav/plugin/` | The WAV plugin: the decoder contract over the library, and its `manifest.toml` |
| `wav/testing/` | `softaux-wav-testing`: what the WAV tests write their files with, from the format's description and with none of the reader's code: any format, chunks in any place, and lengths that are wrong. Not part of any plugin |
| `support/id3/` | `softaux-id3`: ID3 tags, versions 1 and 2, as the player's standard tag keys and pictures. The MP3, the DSD and the WAV decoder read their tags with it |
| `support/vorbis-comment/` | `softaux-vorbis-comment`: Vorbis comments as the player's standard tag keys, and the picture block that goes with them. The FLAC and the Opus decoder read their tags with it, so a field has the same key in both |
| `support/ogg/` | `softaux-ogg`: the Ogg container read as pages and as the packets of one stream, past damaged and missing pages. It knows nothing of what the packets hold; the Opus decoder reads its files with it |
| `support/ogg-testing/` | `softaux-ogg-testing`: what the tests of the Ogg reader and of the Opus decoder write their Ogg pages with, from the format's description and with none of the reader's code. Not part of any plugin |
| `tools/pack/` | `softaux-pack`: makes a built plugin module into a component, makes its `CREDITS.toml`, and writes its package |
| `equalizer/filters/` | `softaux-equalizer-filters`: the equalizer's ten peaking filters and pre-amplifier, with settings that are approached without a click. A plain Rust library with no dependencies |
| `equalizer/plugin/` | The equalizer plugin: the DSP contract over the library, its `manifest.toml`, and its presets in `presets/` |
| `support/dsp/` | `softaux-dsp-support`: what a DSP plugin needs so as not to allocate while it processes, the block arena. The one crate here with `unsafe` code outside the generated bindings and one test's allocator (`tempo/vocoder/tests/allocation.rs`, which counts requests); both run under Miri in CI |
| `scenes/motion/` | `softaux-scenes-motion`: from the bands and levels a visualizer is given to what a scene moves by: bass, middle, treble, level and beat, rising fast and falling steadily. A plain Rust library with no dependencies |
| `scenes/tentacles/` | `softaux-scenes-tentacles`: where every joint of the tentacles is in a frame, the pulse a beat sends along them, and the camera. A plain Rust library |
| `scenes/plugin/` | The scene visualizer plugin: the visualizer contract over the two libraries, its one shader, and its `manifest.toml` |
| `spectrum/levels/` | `softaux-spectrum-levels`: from a magnitude spectrum to levels by pitch that rise at once and fall steadily. A plain Rust library with no dependencies |
| `spectrum/plugin/` | The spectrum analyser plugin: the visualizer contract over the library, its one shader, and its `manifest.toml` |
| `tempo/plugin/` | The tempo and pitch plugin: the DSP contract over the library, and its `manifest.toml`. An effect like the equalizer, with the tempo and the pitch as its parameters; it gives back more or fewer frames than it reads. Built with WebAssembly's vector instructions (`simd128`), by `ci/pack-plugin.sh` and by the tests alike |
| `tempo/vocoder/` | `softaux-tempo-vocoder`: a phase vocoder with its own Fourier transform, which lengthens or shortens audio and reads it back at another speed. Everything it needs is set aside when it is made, and it allocates nothing while it processes. A plain Rust library with no dependencies |
| `tests/` | Tests that load the built plugin packages through the player's Plugin Host and Visualization Host |
| `ci/` | Scripts for the interface copy and the test files |

## The interface copy

`wit/` is a copy of the `wit/` directory of the player's repository, and
`wit/PLAYER_COMMIT` names the player commit it was taken from. That commit is
the pin: the plugins are built for the interface as it was there, and tested
against the Plugin Host of the same commit. Never edit the copy by hand.
Replace it from a checkout of the player:

```sh
ci/update-wit.sh ../softplayer
```

The tests in `tests/` take the Plugin Host and the Visualization Host from
the player's repository at that same commit. After replacing the copy, set
`rev` of both in `Cargo.toml` to the new `wit/PLAYER_COMMIT`.

Building those hosts builds the player's audio output with them, which on
Linux needs the development files of ALSA and PipeWire, and libclang. The
visualizer tests draw, so they need a GPU or a software Vulkan driver such
as Mesa's lavapipe. `.github/workflows/ci.yml` lists the packages.

## Building and testing

The toolchain is pinned in `rust-toolchain.toml`.

```sh
cargo test                       # the decoder library, and the plugins through the Plugin Host
cargo clippy --all-targets -- -D warnings
cargo build --release --target wasm32-unknown-unknown -p softaux-flac-plugin
```

To make a package from the built module:

```sh
cargo run -p softaux-pack -- \
    target/wasm32-unknown-unknown/release/softaux_flac_plugin.wasm \
    flac/plugin/manifest.toml \
    flac-decoder-2.0.0.softaux-plugin
```

### The FLAC test files

The decoder is also tested against the
[IETF FLAC decoder test files](https://github.com/ietf-wg-cellar/flac-test-files),
which are published under CC0 1.0. They are about 260 MiB, so they are fetched
and not committed:

```sh
ci/fetch-test-files.sh           # into test-files/, at a pinned commit
cargo test -- --include-ignored
```

The tests that need them are ignored unless asked for, and one of them also
needs the reference decoder, the `flac` program, to compare with. CI fetches
the files, installs `flac` and runs them all, except the speed measurements.

### The MP3 test files

Short MP3 files are committed in `mp3/decoder/tests/files/`. They were
encoded with LAME from signals worked out in `make.py` beside them, which
says how each was made; the tests work out the same signals to compare with.

The decoder is also tested against the MPEG audio conformance streams for
Layer III and the reference decoder's audio for each, as the
[minimp3](https://github.com/lieff/minimp3) repository holds them, and
against what the `mpg123` program decodes the committed files to. The
streams are about 18 MiB, fetched and not committed:

```sh
ci/fetch-mp3-test-files.sh       # into mp3-test-files/, at a pinned commit
cargo test -p softaux-mp3 -- --include-ignored
```

CI fetches them, installs `mpg123` and runs them all.

### The Opus test files

The Opus decoding is tested against the test streams of the Opus standard
and the reference decoder's audio for each, with the comparison the standard
defines. They are 75 MB to download, checked against the sums in RFC 8251,
and not committed:

```sh
ci/fetch-opus-test-files.sh      # into opus-test-files/
cargo test -p softaux-opus -- --include-ignored
```

CI fetches them and runs the tests. Run them before taking another version
of `opuscule`: most of it was written by an AI agent, as its README says,
and these tests are what it is trusted by.

The Ogg reader is tested on pages the tests write themselves, and on
`support/ogg/tests/files/tone.opus`, a short file written by ffmpeg, against
what `ffprobe` lists in it. `make.sh` beside it says how it was made.

Short Opus files are committed in `opus/decoder/tests/files/`, encoded by
ffmpeg from tones that `make.sh` beside them states; the tests work out the
same tones to compare with, and put the files' packets together anew for
what ffmpeg does not write: another gain, lost pages, headers that are
refused. Ignored tests compare what the files decode to with what the
`ffmpeg` program gives, which CI has.

### The DSD tests

No DSD is committed. The tests make it, from sines, with the sigma-delta
modulator in `dsd/testing/`, and write DSF files around it. Two tests
compare the conversion with what `ffmpeg` makes of the same file; they are
ignored unless asked for:

```sh
cargo test -p softaux-dsd -- --include-ignored
```

CI installs `ffmpeg` and runs them all.

### The WAV tests

No WAV file is committed. The tests write their files with `wav/testing/`.
Uncompressed audio has one right answer, so the ignored tests compare what a
file is played as with what `ffmpeg` gives for it value for value, and read
files `ffmpeg` writes:

```sh
cargo test -p softaux-wav -- --include-ignored
```

### Decoding speed

Measured through the Plugin Host, with the packaged plugin, on an AMD Ryzen 9
3900X (figures from 2026-11-30; they include starting the plugin):

| File | Speed |
| --- | --- |
| 16 bits, 44.1 kHz, stereo | about 450 times real time |
| 24 bits, 96 kHz, stereo | about 180 times real time |
| MP3, 128 kbit/s, 44.1 kHz, stereo (2026-12-12) | about 550 times real time |
| DSD64, stereo, to 88.2 kHz (2026-12-13) | about 85 times real time |
| DSD256, stereo, to 88.2 kHz (2026-12-13) | about 23 times real time |
| Opus, the test streams of the standard, in stereo (2026-12-19) | 123 to 438 times real time |
| WAV, 24 bits, 96 kHz, stereo (2026-12-20) | about 1200 times real time |

```sh
cargo test -p softaux-plugin-tests --test speed -- --ignored --nocapture
```

The Opus figures need the test streams, fetched by
`ci/fetch-opus-test-files.sh`. A song of six minutes at 128 kbit/s in stereo
was decoded at about 155 times real time.

### Test results in Nornheim

CI runs the tests through `ci/test-trx.py`, which writes their results as
TRX files, and uploads those to Nornheim, where the plugins' stories are
kept. A comment above a test says which story or acceptance criterion it
verifies:

```rust
// nornheim: SOFT-43
#[test]
fn seek_returns_the_sample_asked_for() { ... }
```

### The equalizer's bands together

The equalizer's bands are each an octave wide and overlap, as in the graphic
equalizers it is modelled on: neighbours raised alike raise what lies between
them by more than either is set to. With every band at +6 dB, at 48 kHz, the
response from 31 Hz to 16 kHz lies between 6.6 and 9.3 dB. Each shipped
preset lowers the pre-amplifier by what its bands together raise their
loudest pitch, so that no preset makes anything louder than it was.

## Releasing a plugin

A release is made by pushing a tag that names the plugin and its version,
`<name>-v<version>`:

```sh
git tag flac-decoder-v2.0.0
git push origin flac-decoder-v2.0.0
```

The Release workflow then builds and packs the plugin, runs the tests, and
creates a release holding `flac-decoder-2.0.0.softaux-plugin` and its
SHA-256. It fails if the version in the tag is not the version in the
plugin's `manifest.toml`. A plugin that holds work of others under a licence
that asks for its notice, which the Opus decoder does, has a `NOTICE` beside
its manifest, and the release holds that too. The player's build downloads the package of the
release its repository names and checks it against the SHA-256 recorded
there.

A plugin's presets are the files of the `presets` directory beside its
manifest; they go into the package.

A package holds a `CREDITS.toml`: the works of others the plugin contains,
which the player lists in its credits and in the plugin's details. The pack
tool makes it. The crates come from Cargo's dependency graph of the plugin,
as built for `wasm32-unknown-unknown`, each with its version, authors,
licence and its page on crates.io. What a plugin contains that is not a
crate is named by hand in a `works.toml` beside its manifest, in the same
form, with the notice its licence asks for; the Opus decoder names the
reference decoder there. A player from before `CREDITS.toml` refuses a
package that holds one.

The package can be built the same way anywhere, and the same commit gives the
same bytes:

```sh
ci/pack-plugin.sh flac-decoder dist
```

## Rules

`CLAUDE.md` holds the rules for code and tests in this repository. They are
the player's.
