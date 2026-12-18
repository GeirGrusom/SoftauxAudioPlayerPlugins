//! Reading past what is wrong with a file.

mod support;

use softaux_ogg::{Error, Event, Gap, MOST_BAD_PAGES, Packet, Packets};
use support::{NO_GRANULE, PageSpec, Piece, events, packets, pattern};

const STREAM: u32 = 0x5eed_0001;

/// Three pages of one packet each, and the packets.
fn three_pages() -> ([Vec<u8>; 3], [Vec<u8>; 3]) {
    let data = [pattern(1, 40), pattern(60, 50), pattern(120, 60)];
    let pages = [
        PageSpec::new(STREAM, 0, &[Piece::End(&data[0])])
            .granule(100)
            .bytes(),
        PageSpec::new(STREAM, 1, &[Piece::End(&data[1])])
            .granule(200)
            .bytes(),
        PageSpec::new(STREAM, 2, &[Piece::End(&data[2])])
            .granule(300)
            .bytes(),
    ];
    (pages, data)
}

// nornheim: SOFT-119/AC2
#[test]
fn page_with_a_wrong_checksum_is_left_out_and_the_next_page_read() {
    let ([first, mut second, third], [first_data, _, third_data]) = three_pages();
    // One bit of the page's audio, which its checksum covers.
    second[40] ^= 0x10;
    let file = [first, second, third].concat();

    assert_eq!(
        packets(&events(&file)),
        [first_data.as_slice(), third_data.as_slice()]
    );
}

// nornheim: SOFT-119/AC2, SOFT-119/AC3
#[test]
fn page_left_out_for_its_checksum_is_reported_as_a_gap_at_the_next_page() {
    let ([first, mut second, third], _) = three_pages();
    second[40] ^= 0x10;
    let third_at = (first.len() + second.len()) as u64;
    let file = [first, second, third].concat();

    let gaps: Vec<_> = events(&file)
        .into_iter()
        .filter(|event| matches!(event, Event::Gap(_)))
        .collect();
    assert_eq!(
        gaps,
        [Event::Gap(Gap {
            offset: third_at,
            expected: 1,
            found: 2,
        })]
    );
}

// nornheim: SOFT-119/AC2
#[test]
fn bytes_between_pages_that_are_no_page_are_passed_over() {
    let ([first, second, third], data) = three_pages();
    // Among them the four bytes a page begins with, twice: once with a
    // version there is none of, once with a page's start and no page.
    let mut rubbish = pattern(7, 300);
    rubbish.extend_from_slice(b"OggS\x01");
    rubbish.extend_from_slice(&pattern(9, 100));
    rubbish.extend_from_slice(&second[..30]);
    let file = [first, rubbish, second, third].concat();

    assert_eq!(
        packets(&events(&file)),
        [data[0].as_slice(), data[1].as_slice(), data[2].as_slice()]
    );
}

// nornheim: SOFT-119/AC2
#[test]
fn bytes_before_the_first_page_are_passed_over() {
    let ([first, second, third], data) = three_pages();
    let file = [pattern(7, 5000), first, second, third].concat();

    assert_eq!(
        packets(&events(&file)),
        [data[0].as_slice(), data[1].as_slice(), data[2].as_slice()]
    );
}

// nornheim: SOFT-119/AC3
#[test]
fn missing_page_is_reported_with_its_place_and_both_page_numbers() {
    let ([first, _, third], [first_data, _, third_data]) = three_pages();
    let third_at = first.len() as u64;
    let file = [first, third].concat();

    assert_eq!(
        events(&file),
        [
            Event::Packet(Packet {
                data: first_data,
                granule: Some(100),
                last: false,
                page_offset: 0,
            }),
            Event::Gap(Gap {
                offset: third_at,
                expected: 1,
                found: 2,
            }),
            Event::Packet(Packet {
                data: third_data,
                granule: Some(300),
                last: false,
                page_offset: third_at,
            }),
        ]
    );
}

// nornheim: SOFT-119/AC3
#[test]
fn packet_whose_middle_page_is_missing_is_left_out_and_the_next_given() {
    let (broken, whole) = (pattern(1, 255 * 3 + 9), pattern(90, 12));
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::Open(&broken[..255])])
            .granule(NO_GRANULE)
            .bytes(),
        // Page 1, with the packet's middle, is not there.
        PageSpec::new(STREAM, 2, &[Piece::End(&broken[510..]), Piece::End(&whole)])
            .continued()
            .bytes(),
    ]
    .concat();

    assert_eq!(packets(&events(&file)), [whole.as_slice()]);
}

// nornheim: SOFT-119/AC3
#[test]
fn packet_whose_last_page_is_missing_is_left_out_and_the_next_given() {
    let (broken, whole) = (pattern(1, 255 + 9), pattern(90, 12));
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::Open(&broken[..255])])
            .granule(NO_GRANULE)
            .bytes(),
        // Page 1, with the packet's end, is not there.
        PageSpec::new(STREAM, 2, &[Piece::End(&whole)]).bytes(),
    ]
    .concat();

    assert_eq!(packets(&events(&file)), [whole.as_slice()]);
}

// nornheim: SOFT-119/AC5
#[test]
fn file_cut_off_inside_its_last_page_gives_the_packets_of_the_pages_before() {
    let ([first, second, third], data) = three_pages();
    let mut file = [first, second, third.clone()].concat();
    file.truncate(file.len() - third.len() / 2);

    assert_eq!(
        packets(&events(&file)),
        [data[0].as_slice(), data[1].as_slice()]
    );
}

// nornheim: SOFT-119/AC5
#[test]
fn file_cut_off_inside_a_page_header_gives_the_packets_of_the_pages_before() {
    let ([first, second, third], data) = three_pages();
    let mut file = [first, second].concat();
    file.extend_from_slice(&third[..20]);

    assert_eq!(
        packets(&events(&file)),
        [data[0].as_slice(), data[1].as_slice()]
    );
}

// nornheim: SOFT-119/AC5
#[test]
fn file_cut_off_before_a_packet_ends_gives_the_packets_that_ended() {
    let (whole, open) = (pattern(1, 30), pattern(90, 255 * 2));
    let file = [
        PageSpec::new(STREAM, 0, &[Piece::End(&whole)]).bytes(),
        PageSpec::new(STREAM, 1, &[Piece::Open(&open)])
            .granule(NO_GRANULE)
            .bytes(),
    ]
    .concat();

    assert_eq!(packets(&events(&file)), [whole.as_slice()]);
}

// nornheim: SOFT-119/AC5
#[test]
fn file_with_nothing_in_it_gives_no_packets() {
    assert_eq!(events(&[]), []);
}

// nornheim: SOFT-119/AC2
#[test]
fn file_of_more_damaged_pages_than_allowed_is_given_up_naming_the_place() {
    let (page, _) = three_pages();
    let mut damaged = page[0].clone();
    damaged[40] ^= 0x10;
    let file = damaged.repeat(MOST_BAD_PAGES + 5);
    let mut reader = Packets::new(file.as_slice());

    let error = reader.next_event().expect_err("the file is given up");

    let given_up_at = (MOST_BAD_PAGES * damaged.len() - damaged.len() + 1) as u64;
    assert!(
        matches!(error, Error::TooDamaged { offset } if offset == given_up_at),
        "{error:?}"
    );
}
