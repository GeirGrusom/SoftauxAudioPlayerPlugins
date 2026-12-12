#!/usr/bin/env python3
"""Makes the MP3 test files in this folder, from signals worked out here.

    python3 make.py

Needs the `lame` encoder (these files were made with LAME 4.0). The files
are committed, so this is run only to change them. Each signal is written
as 16-bit WAV to a temporary folder and encoded with the options beside it
below. The tests work out the same signals to compare with: see
`tests/files.rs`.
"""

import math
import pathlib
import struct
import subprocess
import tempfile
import wave

HERE = pathlib.Path(__file__).parent


def tones(rate, channels, samples):
    """A tone of 440 Hz, and in the second channel one of 660 Hz, at 0.4."""
    for n in range(samples):
        for channel in range(channels):
            pitch = 440 if channel == 0 else 660
            yield 0.4 * math.sin(2 * math.pi * pitch * n / rate)


def click(rate, channels, samples):
    """Silence, with one sample of 0.9 at sample 3000."""
    for n in range(samples):
        for _ in range(channels):
            yield 0.9 if n == 3000 else 0.0


# Name, signal, sample rate, channels, samples, and the options for lame.
FILES = [
    # MPEG-1, variable bit rate, with the information frame LAME writes.
    ("tones-44100-stereo-vbr.mp3", tones, 44100, 2, 44100, ["-V", "5"]),
    # Constant bit rate and no information frame (-t).
    ("tones-44100-stereo-cbr-bare.mp3", tones, 44100, 2, 44100, ["-b", "128", "-t"]),
    # Joint stereo at 48 kHz, constant bit rate with an information frame.
    ("tones-48000-joint-cbr.mp3", tones, 48000, 2, 48000, ["-b", "128", "-m", "j", "--resample", "48"]),
    # MPEG-2.
    ("tones-22050-mono-vbr.mp3", tones, 22050, 1, 22050, ["-V", "6"]),
    # MPEG-2.5.
    ("tones-11025-mono-vbr.mp3", tones, 11025, 1, 11025, ["-V", "7", "--resample", "11.025"]),
    # For where the audio begins and ends.
    ("click-44100-mono-vbr.mp3", click, 44100, 1, 30000, ["-V", "2"]),
]


def main():
    with tempfile.TemporaryDirectory() as folder:
        for name, signal, rate, channels, samples, options in FILES:
            source = pathlib.Path(folder) / "signal.wav"
            with wave.open(str(source), "wb") as out:
                out.setnchannels(channels)
                out.setsampwidth(2)
                out.setframerate(rate)
                values = [round(value * 32767) for value in signal(rate, channels, samples)]
                out.writeframes(struct.pack(f"<{len(values)}h", *values))
            subprocess.run(
                ["lame", "--quiet", "--noreplaygain", *options, str(source), str(HERE / name)],
                check=True,
            )


if __name__ == "__main__":
    main()
