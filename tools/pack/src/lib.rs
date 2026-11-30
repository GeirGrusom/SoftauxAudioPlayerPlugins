//! Makes a plugin module built for `wasm32-unknown-unknown` into a component
//! and writes its plugin package: a zip archive holding `manifest.toml` and
//! `plugin.wasm`, the layout the player's Plugin Host reads.
//!
//! The same bytes in give the same package out: entries carry no time of
//! their own.

use std::io::{Cursor, Write};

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

/// The plugin package holding `manifest` and the component made of `module`.
pub fn package(module: &[u8], manifest: &[u8]) -> Result<Vec<u8>, String> {
    let component = component(module)?;
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().last_modified_time(DateTime::default());
    for (name, contents) in [("manifest.toml", manifest), ("plugin.wasm", &component[..])] {
        archive
            .start_file(name, options)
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

    // nornheim: SOFT-45
    #[test]
    fn bytes_that_are_not_a_module_are_refused() {
        let error = package(b"not a module", b"").unwrap_err();

        assert!(error.contains("magic"), "the whole error: {error}");
    }
}
