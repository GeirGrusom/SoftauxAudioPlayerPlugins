//! The decoder against the test streams of the Opus standard, as RFC 6716
//! says in section 6 with the streams of RFC 8251.
//!
//! The streams are fetched and the comparison is slow, so these tests are
//! ignored unless asked for:
//!
//! ```text
//! ci/fetch-opus-test-files.sh
//! cargo test -p softaux-opus -- --include-ignored
//! ```

mod support;

use softaux_opus::{Layout, PacketDecoder};
use support::{STREAMS, packets, quality, reference, to_16_bits};

/// What the standard recommends that a decoder reaches at 48 kHz. One that
/// reaches 0 passes.
const RECOMMENDED: f64 = 90.0;

/// A test stream decoded, in the range of 16 bits.
fn decoded(stream: u32, layout: &Layout) -> Vec<f32> {
    let mut decoder = PacketDecoder::new(layout).unwrap();
    let mut audio = Vec::new();
    for packet in packets(stream) {
        let samples = decoder.decode(&packet.data).unwrap();
        audio.extend(samples.iter().copied().map(to_16_bits));
    }
    audio
}

/// The streams with less than the recommended quality, with what they have.
fn below_recommended(quality_of: impl Fn(u32) -> f64 + Sync) -> Vec<(u32, f64)> {
    let mut all: Vec<(u32, f64)> = std::thread::scope(|scope| {
        let quality_of = &quality_of;
        let running: Vec<_> = STREAMS
            .map(|stream| scope.spawn(move || (stream, quality_of(stream))))
            .collect();
        running.into_iter().map(|one| one.join().unwrap()).collect()
    });
    for (stream, quality) in &all {
        println!("stream {stream:2}: {quality:.2}");
    }
    all.retain(|(_, quality)| *quality < RECOMMENDED);
    all
}

// nornheim: SOFT-118/AC1
#[test]
#[ignore = "needs the streams of ci/fetch-opus-test-files.sh"]
fn standard_test_streams_in_stereo_have_the_quality_the_standard_recommends() {
    let below = below_recommended(|stream| {
        quality(
            &reference(stream, ""),
            &decoded(stream, &Layout::stereo()),
            2,
        )
    });

    assert_eq!(below, []);
}

// nornheim: SOFT-118/AC1
#[test]
#[ignore = "needs the streams of ci/fetch-opus-test-files.sh"]
fn standard_test_streams_in_mono_have_the_quality_the_standard_recommends() {
    let below = below_recommended(|stream| {
        // The reference has the one channel twice.
        let reference: Vec<f32> = reference(stream, "m")
            .as_chunks()
            .0
            .iter()
            .map(|[left, right]| 0.5 * (left + right))
            .collect();
        quality(&reference, &decoded(stream, &Layout::mono()), 1)
    });

    assert_eq!(below, []);
}

// nornheim: SOFT-118/AC1
#[test]
#[ignore = "needs the streams of ci/fetch-opus-test-files.sh"]
fn packets_of_the_standard_test_streams_end_with_the_range_their_encoder_ended_with() {
    let mut other = Vec::new();
    for stream in STREAMS {
        let mut decoder = PacketDecoder::new(&Layout::stereo()).unwrap();
        for (number, packet) in packets(stream).into_iter().enumerate() {
            decoder.decode(&packet.data).unwrap();
            if decoder.final_range() != packet.final_range {
                other.push((stream, number));
            }
        }
    }

    assert_eq!(other, []);
}
