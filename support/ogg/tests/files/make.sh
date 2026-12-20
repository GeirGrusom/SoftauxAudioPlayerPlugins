#!/bin/sh
# How tone.opus was made: a second and a half of a tone, as Opus in pages of
# a fifth of a second, by ffmpeg 9.1 with libopus. It is committed, since
# another version need not write the same bytes; tests/real_file.rs holds
# what ffprobe says of it:
#
#   ffprobe -show_entries packet=size,pts -of csv=p=0 tone.opus
set -eu
cd "$(dirname "$0")"
ffmpeg -hide_banner -loglevel error -y \
    -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=1.5" \
    -ac 1 -c:a libopus -b:a 24k -page_duration 200000 \
    -metadata title="Ogg reader test" -fflags +bitexact -flags:a +bitexact \
    tone.opus
