#!/bin/sh
# How the files here were made, by ffmpeg 9.1 with libopus and libvorbis.
# They are committed, since another version need not write the same bytes.
# The tests work out the same signals to compare with.
set -eu
cd "$(dirname "$0")"

encode() {
    # $1: the signal, $2: its channel layout, $3: the file, then options.
    signal=$1 layout=$2 file=$3
    shift 3
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "aevalsrc=$signal:s=48000:c=$layout" \
        "$@" -fflags +bitexact -flags:a +bitexact "$file"
}

tone() {
    # A sine of $1 Hz at half of full scale.
    echo "0.5*sin(2*PI*$1*t)"
}

# 35,040 frames, which is 36 and a half packets: the last packet holds
# more than the audio has.
encode "$(tone 1000):d=0.73" mono mono.opus -c:a libopus -b:a 64k
encode "$(tone 1000)|$(tone 2000):d=0.5" stereo stereo.opus -c:a libopus -b:a 96k

# A tone of its own in each channel, in ffmpeg's order, which is the
# player's: 400 Hz in the first, 200 Hz more in each after it, and 60 Hz in
# the low-frequency one, which holds nothing higher. The mapping family is
# named, since without it this ffmpeg puts the channels of the layouts of
# five and of seven in another order than it reads them back in.
encode "$(tone 400)|$(tone 600)|$(tone 800):d=0.5" 3.0 surround-3.opus -c:a libopus -mapping_family 1 -b:a 96k
encode "$(tone 400)|$(tone 600)|$(tone 800)|$(tone 1000):d=0.5" quad surround-4.opus -c:a libopus -mapping_family 1 -b:a 128k
encode "$(tone 400)|$(tone 600)|$(tone 800)|$(tone 1000)|$(tone 1200):d=0.5" 5.0 surround-5.opus -c:a libopus -mapping_family 1 -b:a 160k
encode "$(tone 400)|$(tone 600)|$(tone 800)|$(tone 60)|$(tone 1000)|$(tone 1200):d=0.5" 5.1 surround-6.opus -c:a libopus -mapping_family 1 -b:a 192k
encode "$(tone 400)|$(tone 600)|$(tone 800)|$(tone 60)|$(tone 1000)|$(tone 1200)|$(tone 1400):d=0.5" 6.1 surround-7.opus -c:a libopus -mapping_family 1 -b:a 224k
encode "$(tone 400)|$(tone 600)|$(tone 800)|$(tone 60)|$(tone 1000)|$(tone 1200)|$(tone 1400)|$(tone 1600):d=0.5" 7.1 surround-8.opus -c:a libopus -mapping_family 1 -b:a 256k

# One recording of a second, cut in two at frame 20,741.
encode "$(tone 6000):d=1" mono joined-first.opus -af atrim=end_sample=20741 -c:a libopus -b:a 96k
encode "$(tone 6000):d=1" mono joined-second.opus -af atrim=start_sample=20741,asetpts=N/SR/TB -c:a libopus -b:a 96k

# Not Opus: Vorbis in the same container.
encode "$(tone 1000):d=0.2" mono vorbis.ogg -c:a libvorbis -q:a 0

# Tags, as ffmpeg writes them: it names the fields itself. The loudness
# tags are Opus's own, in steps of 1/256 dB: minus five and plus one.
encode "$(tone 1000):d=0.2" mono tagged.opus -c:a libopus -b:a 64k \
    -metadata title="Sång" -metadata artist="The Artist" \
    -metadata album="The Album" -metadata album_artist="The Album Artist" \
    -metadata date="2024-03-01" -metadata genre="Metal" \
    -metadata track="3/12" -metadata disc="1/2" \
    -metadata comment="A note" \
    -metadata R128_TRACK_GAIN="-1280" -metadata R128_ALBUM_GAIN="256"
