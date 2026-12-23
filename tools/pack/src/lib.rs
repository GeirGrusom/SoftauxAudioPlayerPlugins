//! Makes a plugin module built for `wasm32-unknown-unknown` into a component
//! and writes its plugin package: a zip archive holding `manifest.toml`,
//! `plugin.wasm`, the plugin's `CREDITS.toml` when it contains work of
//! others, and its presets under `presets/`, the layout the player's
//! Plugin Host reads.
//!
//! The same bytes in give the same package out: entries carry no time of
//! their own, and presets are written in name order.

pub mod credits;

use std::io::{Cursor, Write};
use std::path::Path;

use wit_component::ComponentEncoder;
use zip::write::SimpleFileOptions;
use zip::{DateTime, ZipWriter};

/// Makes `module` a component. Fails when the module is not one built from
/// the plugin interface, which is so when it imports anything outside its
/// world: the error names the import.
pub fn component(module: &[u8]) -> Result<Vec<u8>, String> {
    ComponentEncoder::default()
        .module(module)
        .and_then(|encoder| encoder.validate(true).encode())
        .map_err(|error| format!("{error:#}"))
}

/// A preset that ships with a plugin: its file's name, such as
/// `Bass boost.toml`, and the file's contents.
pub type Preset = (String, Vec<u8>);

/// The presets beside a plugin's manifest: the files of the `presets`
/// directory there, in name order. A plugin without that directory has none.
pub fn presets_beside(manifest: &Path) -> Result<Vec<Preset>, String> {
    let directory = manifest.with_file_name("presets");
    let listing = match std::fs::read_dir(&directory) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("reading {}: {error}", directory.display())),
    };
    let mut presets = Vec::new();
    for entry in listing {
        let path = entry
            .map_err(|error| format!("reading {}: {error}", directory.display()))?
            .path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("{} has a name that is not text", path.display()))?
            .to_owned();
        let contents =
            std::fs::read(&path).map_err(|error| format!("reading {}: {error}", path.display()))?;
        presets.push((name, contents));
    }
    presets.sort();
    Ok(presets)
}

/// The plugin package holding `manifest`, the component made of `module`,
/// `credits` as its `CREDITS.toml` when it has one, and `presets` under
/// `presets/`, in name order whatever order they are given in.
pub fn package(
    module: &[u8],
    manifest: &[u8],
    credits: Option<&[u8]>,
    presets: &[Preset],
) -> Result<Vec<u8>, String> {
    archive(&component(module)?, manifest, credits, presets)
}

/// The archive a plugin package is, of a component that has been made.
pub fn archive(
    component: &[u8],
    manifest: &[u8],
    credits: Option<&[u8]>,
    presets: &[Preset],
) -> Result<Vec<u8>, String> {
    let mut presets: Vec<&Preset> = presets.iter().collect();
    presets.sort();
    let mut entries = vec![
        ("manifest.toml".to_owned(), manifest),
        ("plugin.wasm".to_owned(), component),
    ];
    if let Some(credits) = credits {
        entries.push(("CREDITS.toml".to_owned(), credits));
    }
    for (name, contents) in presets {
        entries.push((format!("presets/{name}"), contents));
    }
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().last_modified_time(DateTime::default());
    for (name, contents) in entries {
        archive
            .start_file(&name, options)
            .and_then(|()| archive.write_all(contents).map_err(Into::into))
            .map_err(|error| format!("writing {name}: {error}"))?;
    }
    archive
        .finish()
        .map(Cursor::into_inner)
        .map_err(|error| format!("finishing the package: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module that imports `fd_write` from WASI, as one built with a
    /// toolchain that assumes WASI does: the header, one function type, and
    /// the import.
    fn module_importing_wasi() -> Vec<u8> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        // Type section: one type, a function of no parameters and no results.
        module.extend([0x01, 0x04, 0x01, 0x60, 0x00, 0x00]);
        // Import section: one import, of a function of that type.
        let (from, name) = (b"wasi_snapshot_preview1", b"fd_write");
        let mut imports = vec![0x01, from.len() as u8];
        imports.extend(from);
        imports.push(name.len() as u8);
        imports.extend(name);
        imports.extend([0x00, 0x00]);
        module.push(0x02);
        module.push(imports.len() as u8);
        module.extend(imports);
        module
    }

    // nornheim: SOFT-45
    #[test]
    fn module_that_imports_from_wasi_is_refused_naming_the_import() {
        let error = component(&module_importing_wasi()).unwrap_err();

        assert!(
            error.contains("wasi_snapshot_preview1"),
            "the whole error: {error}"
        );
    }

    fn preset(name: &str, contents: &str) -> Preset {
        (name.to_owned(), contents.as_bytes().to_vec())
    }

    /// The names of a package's entries, in the order they are stored.
    fn entries(package: Vec<u8>) -> Vec<String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(package)).unwrap();
        (0..archive.len())
            .map(|index| {
                archive
                    .by_index(index)
                    .unwrap()
                    .name()
                    .unwrap()
                    .into_owned()
            })
            .collect()
    }

    // nornheim: SOFT-56
    #[test]
    fn presets_are_packed_under_presets_in_name_order() {
        let presets = [preset("Rock.toml", "a = 1"), preset("Flat.toml", "a = 0")];

        let package = archive(b"component", b"manifest", None, &presets).unwrap();

        assert_eq!(
            entries(package),
            [
                "manifest.toml",
                "plugin.wasm",
                "presets/Flat.toml",
                "presets/Rock.toml"
            ]
        );
    }

    // nornheim: SOFT-56
    #[test]
    fn preset_is_packed_with_the_contents_of_its_file() {
        let package = archive(
            b"component",
            b"manifest",
            None,
            &[preset("Flat.toml", "a = 0")],
        )
        .unwrap();

        let mut archive = zip::ZipArchive::new(Cursor::new(package)).unwrap();
        let mut contents = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("presets/Flat.toml").unwrap(),
            &mut contents,
        )
        .unwrap();
        assert_eq!(contents, "a = 0");
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn credits_are_packed_as_credits_toml_after_the_component() {
        let presets = [preset("Flat.toml", "a = 0")];

        let package = archive(b"component", b"manifest", Some(b"credits"), &presets).unwrap();

        assert_eq!(
            entries(package),
            [
                "manifest.toml",
                "plugin.wasm",
                "CREDITS.toml",
                "presets/Flat.toml"
            ]
        );
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn credits_are_packed_with_the_text_they_were_given_as() {
        let package = archive(b"component", b"manifest", Some(b"[[work]]"), &[]).unwrap();

        let mut archive = zip::ZipArchive::new(Cursor::new(package)).unwrap();
        let mut contents = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("CREDITS.toml").unwrap(), &mut contents)
            .unwrap();
        assert_eq!(contents, "[[work]]");
    }

    // nornheim: SOFT-56
    #[test]
    fn plugin_without_presets_is_packed_as_its_manifest_and_component_alone() {
        let package = archive(b"component", b"manifest", None, &[]).unwrap();

        assert_eq!(entries(package), ["manifest.toml", "plugin.wasm"]);
    }

    // nornheim: SOFT-56
    #[test]
    fn presets_given_in_another_order_give_the_same_package() {
        let (flat, rock) = (preset("Flat.toml", "a = 0"), preset("Rock.toml", "a = 1"));

        let one = archive(
            b"component",
            b"manifest",
            None,
            &[flat.clone(), rock.clone()],
        )
        .unwrap();
        let other = archive(b"component", b"manifest", None, &[rock, flat]).unwrap();

        assert!(one == other);
    }

    /// A directory for a test, with a plugin's manifest in it.
    fn plugin_directory(test: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("softaux-pack-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("manifest.toml"), "").unwrap();
        directory
    }

    // nornheim: SOFT-56
    #[test]
    fn presets_beside_a_manifest_are_the_files_of_its_presets_directory_in_name_order() {
        let directory = plugin_directory("with-presets");
        std::fs::create_dir(directory.join("presets")).unwrap();
        std::fs::write(directory.join("presets/Rock.toml"), "a = 1").unwrap();
        std::fs::write(directory.join("presets/Flat.toml"), "a = 0").unwrap();

        let presets = presets_beside(&directory.join("manifest.toml")).unwrap();

        assert_eq!(
            presets,
            [preset("Flat.toml", "a = 0"), preset("Rock.toml", "a = 1")]
        );
    }

    // nornheim: SOFT-56
    #[test]
    fn manifest_with_no_presets_directory_beside_it_has_no_presets() {
        let directory = plugin_directory("without-presets");

        let presets = presets_beside(&directory.join("manifest.toml")).unwrap();

        assert_eq!(presets, []);
    }

    // nornheim: SOFT-45
    #[test]
    fn bytes_that_are_not_a_module_are_refused() {
        let error = package(b"not a module", b"", None, &[]).unwrap_err();

        assert!(error.contains("magic"), "the whole error: {error}");
    }
}
