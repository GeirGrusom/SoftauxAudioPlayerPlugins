//! What the packages say they contain of others' work: the `CREDITS.toml`
//! the pack tool put in each.

use std::io::{Cursor, Read};

use softaux_pack::credits::{Work, named};
use softaux_plugin_tests::{MP3_PACKAGE, OPUS_PACKAGE};

/// The works a package's `CREDITS.toml` lists.
fn works(package: &[u8]) -> Vec<Work> {
    let mut archive = zip::ZipArchive::new(Cursor::new(package)).unwrap();
    let mut text = String::new();
    archive
        .by_name("CREDITS.toml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    named(&text).unwrap()
}

fn work(package: &[u8], name: &str) -> Work {
    works(package)
        .into_iter()
        .find(|work| work.name == name)
        .unwrap_or_else(|| panic!("the credits do not name {name}"))
}

// nornheim: SOFT-148/AC2
#[test]
fn opus_decoder_credits_name_opuscule_under_mpl_with_where_its_source_is() {
    let opuscule = work(OPUS_PACKAGE, "opuscule");

    assert_eq!(
        (opuscule.licence.as_str(), opuscule.source.as_str()),
        (
            "MPL-2.0",
            format!("https://crates.io/crates/opuscule/{}", opuscule.version).as_str()
        )
    );
}

// nornheim: SOFT-148/AC2
#[test]
fn opus_decoder_credits_name_the_reference_decoder_under_its_licence() {
    let reference = work(OPUS_PACKAGE, "Opus reference decoder (libopus)");

    assert_eq!(reference.licence, "BSD-3-Clause");
}

// nornheim: SOFT-148/AC2
#[test]
fn opus_decoder_credits_carry_the_reference_decoders_copyright_notice() {
    let reference = work(OPUS_PACKAGE, "Opus reference decoder (libopus)");

    assert!(
        reference
            .notice
            .starts_with("Copyright 2001-2023 Xiph.Org, Skype Limited, Octasic,"),
        "the notice: {}",
        reference.notice
    );
}

// nornheim: SOFT-148/AC3
#[test]
fn mp3_decoder_credits_name_nanomp3_with_its_licence() {
    assert_eq!(work(MP3_PACKAGE, "nanomp3").licence, "MIT OR Apache-2.0");
}
