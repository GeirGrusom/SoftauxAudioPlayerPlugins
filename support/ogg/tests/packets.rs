//! Packets put together from whole, undamaged pages.

mod support;

use std::io::Cursor;

use softaux_ogg::{Event, Packet, Packets, TooLarge};
use support::{NO_GRANULE, PageSpec, Piece, events, events_of, packets, pattern};

const STREAM: u32 = 0x5eed_0001;

// nornheim: SOFT-119/AC1
#[test]
fn packet_laid_over_three_pages_is_given_back_whole() {
    let packet = pattern(1, 255 * 4 + 100);
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::Open(&packet[..510])])
            .granule(NO_GRANULE)
            .bytes(),
        PageSpec::new(STREAM, 1, &[Piece::Open(&packet[510..1020])])
            .granule(NO_GRANULE)
            .continued()
            .bytes(),
        PageSpec::new(STREAM, 2, &[Piece::End(&packet[1020..])])
            .continued()
            .bytes(),
    ]
    .concat();

    assert_eq!(packets(&events(&file)), [packet.as_slice()]);
}

// nornheim: SOFT-119/AC1
#[test]
fn three_packets_in_one_page_are_given_back_in_their_order() {
    let (first, second, third) = (pattern(1, 10), pattern(50, 300), pattern(100, 20));
    let file = PageSpec::new(
        STREAM,
        0,
        &[Piece::End(&first), Piece::End(&second), Piece::End(&third)],
    )
    .bytes();

    assert_eq!(
        packets(&events(&file)),
        [first.as_slice(), second.as_slice(), third.as_slice()]
    );
}

// nornheim: SOFT-119/AC1
#[test]
fn packet_ending_in_a_page_that_begins_another_is_kept_apart_from_it() {
    let (long, short) = (pattern(1, 255 + 7), pattern(90, 5));
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::Open(&long[..255])])
            .granule(NO_GRANULE)
            .bytes(),
        PageSpec::new(STREAM, 1, &[Piece::End(&long[255..]), Piece::End(&short)])
            .continued()
            .bytes(),
    ]
    .concat();

    assert_eq!(packets(&events(&file)), [long.as_slice(), short.as_slice()]);
}

// nornheim: SOFT-119/AC1
#[test]
fn packet_of_exactly_255_bytes_is_given_back_at_that_length() {
    let packet = pattern(1, 255);
    let file = PageSpec::new(STREAM, 0, &[Piece::End(&packet)]).bytes();

    assert_eq!(packets(&events(&file)), [packet.as_slice()]);
}

// nornheim: SOFT-119/AC1
#[test]
fn packet_with_nothing_in_it_is_given_back_empty() {
    let after = pattern(1, 3);
    let file = PageSpec::new(STREAM, 0, &[Piece::End(&[]), Piece::End(&after)]).bytes();

    assert_eq!(packets(&events(&file)), [&[][..], after.as_slice()]);
}

// nornheim: SOFT-119/AC1
#[test]
fn page_position_is_given_with_the_last_packet_that_ends_in_the_page() {
    let (first, second) = (pattern(1, 10), pattern(50, 10));
    let file = PageSpec::new(STREAM, 0, &[Piece::End(&first), Piece::End(&second)])
        .granule(1920)
        .bytes();

    let granules: Vec<_> = events(&file)
        .iter()
        .map(|event| match event {
            Event::Packet(packet) => packet.granule,
            other => panic!("expected a packet, found {other:?}"),
        })
        .collect();
    assert_eq!(granules, [None, Some(1920)]);
}

// nornheim: SOFT-119/AC1
#[test]
fn packet_is_given_with_the_place_of_the_page_it_ends_in() {
    let packet = pattern(1, 255 + 4);
    let first_page = PageSpec::new(STREAM, 0, &[Piece::Open(&packet[..255])])
        .granule(NO_GRANULE)
        .bytes();
    let second_page = PageSpec::new(STREAM, 1, &[Piece::End(&packet[255..])])
        .granule(960)
        .continued()
        .bytes();
    let file = [first_page.clone(), second_page].concat();

    assert_eq!(
        events(&file),
        [Event::Packet(Packet {
            data: packet,
            granule: Some(960),
            last: false,
            page_offset: first_page.len() as u64,
        })]
    );
}

// nornheim: SOFT-119/AC1
#[test]
fn last_packet_of_the_last_page_is_marked_as_the_last() {
    let (first, second) = (pattern(1, 10), pattern(50, 10));
    let file = PageSpec::new(STREAM, 0, &[Piece::End(&first), Piece::End(&second)])
        .last()
        .bytes();

    let last: Vec<_> = events(&file)
        .iter()
        .map(|event| match event {
            Event::Packet(packet) => packet.last,
            other => panic!("expected a packet, found {other:?}"),
        })
        .collect();
    assert_eq!(last, [false, true]);
}

// nornheim: SOFT-119/AC4
#[test]
fn pages_of_another_stream_are_passed_over() {
    const OTHER: u32 = 0x0bad_0002;
    let (first, second, foreign) = (pattern(1, 10), pattern(50, 10), pattern(200, 10));
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::End(&first)]).bytes(),
        PageSpec::new(OTHER, 0, &[Piece::End(&foreign)]).bytes(),
        PageSpec::new(OTHER, 1, &[Piece::End(&foreign)]).bytes(),
        PageSpec::new(STREAM, 1, &[Piece::End(&second)]).bytes(),
    ]
    .concat();

    assert_eq!(
        events(&file),
        [
            Event::Packet(Packet {
                data: first,
                granule: Some(0),
                last: false,
                page_offset: 0,
            }),
            Event::Packet(Packet {
                data: second,
                granule: Some(0),
                last: false,
                page_offset: 3 * 38,
            }),
        ]
    );
}

// nornheim: SOFT-119/AC4
#[test]
fn stream_read_is_the_one_the_file_begins_with() {
    const OTHER: u32 = 0x0bad_0002;
    let data = pattern(1, 10);
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::End(&data)]).bytes(),
        PageSpec::new(OTHER, 0, &[Piece::End(&data)]).bytes(),
    ]
    .concat();
    let mut reader = Packets::new(file.as_slice());
    while reader.next_event().expect("the file is read").is_some() {}

    assert_eq!(reader.serial(), Some(STREAM));
}

// nornheim: SOFT-119/AC4
#[test]
fn stream_that_follows_the_end_of_the_first_is_left_unread() {
    const NEXT: u32 = 0x0bad_0002;
    let (ours, theirs) = (pattern(1, 10), pattern(50, 10));
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::End(&ours)])
            .last()
            .bytes(),
        PageSpec::new(NEXT, 0, &[Piece::End(&theirs)]).bytes(),
        // Even a page that claims to be of the first stream.
        PageSpec::new(STREAM, 1, &[Piece::End(&theirs)]).bytes(),
    ]
    .concat();

    assert_eq!(packets(&events(&file)), [ours.as_slice()]);
}

#[test]
fn packet_above_the_limit_is_left_out_and_reported_with_the_limit() {
    let (large, small) = (pattern(1, 255 * 3 + 1), pattern(90, 5));
    let first_page = PageSpec::new(STREAM, 0, &[Piece::Open(&large[..510])])
        .granule(NO_GRANULE)
        .bytes();
    let second_page = PageSpec::new(STREAM, 1, &[Piece::End(&large[510..]), Piece::End(&small)])
        .granule(960)
        .continued()
        .bytes();
    let file = [first_page.clone(), second_page].concat();

    let events = events_of(Packets::new(file.as_slice()).with_packet_limit(600))
        .expect("the file is read to its end");

    assert_eq!(
        events,
        [
            Event::TooLarge(TooLarge {
                offset: first_page.len() as u64,
                limit: 600,
            }),
            Event::Packet(Packet {
                data: small,
                granule: Some(960),
                last: false,
                page_offset: first_page.len() as u64,
            }),
        ]
    );
}

/// Three pages of one packet each, the second packet ending in the third
/// page, and the place of each page.
fn pages_to_jump_in() -> (Vec<u8>, [u64; 3], [Vec<u8>; 3]) {
    let data = [pattern(1, 40), pattern(60, 255 + 9), pattern(120, 60)];
    let pages = [
        PageSpec::new(STREAM, 0, &[Piece::End(&data[0])])
            .granule(100)
            .bytes(),
        PageSpec::new(STREAM, 1, &[Piece::Open(&data[1][..255])])
            .granule(NO_GRANULE)
            .bytes(),
        PageSpec::new(
            STREAM,
            2,
            &[Piece::End(&data[1][255..]), Piece::End(&data[2])],
        )
        .granule(300)
        .continued()
        .bytes(),
    ];
    let second_at = pages[0].len() as u64;
    let third_at = second_at + pages[1].len() as u64;
    (pages.concat(), [0, second_at, third_at], data)
}

fn events_after_jump(file: &[u8], to: u64) -> Vec<Event> {
    let mut reader = Packets::new(Cursor::new(file));
    reader
        .next_event()
        .expect("the file is read")
        .expect("the file has a first packet");
    reader.jump(to).expect("the place is in the file");
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().expect("the file is read") {
        events.push(event);
    }
    events
}

// nornheim: SOFT-121/AC4
#[test]
fn jump_to_inside_a_page_goes_on_with_the_packets_of_the_next_page() {
    let (file, [_, second_at, _], data) = pages_to_jump_in();

    let events = events_after_jump(&file, 10);

    assert_eq!(
        events.first(),
        Some(&Event::Packet(Packet {
            data: data[1].clone(),
            granule: None,
            last: false,
            page_offset: second_at + 255 + 28,
        }))
    );
}

// nornheim: SOFT-121/AC4
#[test]
fn jump_to_a_page_that_begins_inside_a_packet_gives_only_the_packets_that_begin_after() {
    let (file, [_, _, third_at], data) = pages_to_jump_in();

    let events = events_after_jump(&file, third_at);

    assert_eq!(
        events,
        [Event::Packet(Packet {
            data: data[2].clone(),
            granule: Some(300),
            last: false,
            page_offset: third_at,
        })]
    );
}

// nornheim: SOFT-121/AC4
#[test]
fn pages_read_after_a_jump_are_given_with_their_place_in_the_file() {
    let (file, [_, second_at, third_at], _) = pages_to_jump_in();
    let mut reader = Packets::new(Cursor::new(file.as_slice()));
    reader
        .pages()
        .jump(second_at - 5)
        .expect("the place is in the file");

    let mut found = Vec::new();
    while let Some(page) = reader.pages().next_page().expect("the file is read") {
        found.push((page.offset, page.sequence, page.granule));
    }

    assert_eq!(found, [(second_at, 1, None), (third_at, 2, Some(300))]);
}
