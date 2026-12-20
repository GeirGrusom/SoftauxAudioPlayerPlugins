//! Single packets, sound and damaged.

mod support;

use softaux_opus::{Layout, PacketDecoder, PacketError};
use support::{STREAMS, packets};

/// A packet of one frame of 20 ms with nothing in it, which an encoder
/// sends for silence.
const SILENT_20_MS: [u8; 1] = [0b1111_1100];

// nornheim: SOFT-118
#[test]
fn stereo_packet_of_20_ms_gives_960_frames_of_two_samples() {
    let mut decoder = PacketDecoder::new(&Layout::stereo()).unwrap();

    let samples = decoder.decode(&SILENT_20_MS).unwrap();

    assert_eq!(samples, [0.0; 960 * 2]);
}

// nornheim: SOFT-118
#[test]
fn packet_of_no_bytes_is_refused_as_damaged() {
    let mut decoder = PacketDecoder::new(&Layout::stereo()).unwrap();

    assert_eq!(decoder.decode(&[]), Err(PacketError::Packet));
}

// nornheim: SOFT-118
#[test]
fn layout_with_a_channel_of_a_stream_it_does_not_have_is_refused() {
    let layout = Layout {
        streams: 1,
        coupled: 0,
        mapping: vec![0, 1],
    };

    assert_eq!(PacketDecoder::new(&layout).err(), Some(PacketError::Layout));
}

// nornheim: SOFT-118
#[test]
#[ignore = "needs the streams of ci/fetch-opus-test-files.sh"]
fn stream_decoded_after_a_reset_gives_the_samples_it_gave_the_first_time() {
    let packets = packets(1);
    let mut decoder = PacketDecoder::new(&Layout::stereo()).unwrap();
    let decode = |decoder: &mut PacketDecoder| -> Vec<f32> {
        packets[..200]
            .iter()
            .flat_map(|packet| decoder.decode(&packet.data).unwrap().to_vec())
            .collect()
    };
    let first = decode(&mut decoder);

    decoder.reset();

    assert!(decode(&mut decoder) == first, "the samples differ");
}

/// Numbers that are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

// nornheim: SOFT-118
#[test]
#[ignore = "needs the streams of ci/fetch-opus-test-files.sh"]
fn packet_with_damaged_contents_gives_as_many_frames_as_it_did_or_is_refused() {
    let mut numbers = Numbers(0x5EED);
    let mut unlike = Vec::new();
    for stream in STREAMS {
        let mut sound = PacketDecoder::new(&Layout::stereo()).unwrap();
        let mut damaged = PacketDecoder::new(&Layout::stereo()).unwrap();
        for (number, packet) in packets(stream).into_iter().enumerate() {
            let frames = sound.decode(&packet.data).unwrap().len();
            let mut data = packet.data;
            // The first two bytes say how many frames there are.
            for _ in 0..numbers.next(4) {
                if data.len() > 2 {
                    let at = 2 + numbers.next(data.len() - 2);
                    data[at] = numbers.next(256) as u8;
                }
            }
            if numbers.next(8) == 0 {
                data.truncate(1 + numbers.next(data.len()));
            }
            match damaged.decode(&data) {
                Ok(samples) if samples.len() == frames => {}
                Err(PacketError::Packet) => {}
                other => unlike.push((stream, number, other.map(<[f32]>::len))),
            }
        }
    }

    assert_eq!(unlike, []);
}
