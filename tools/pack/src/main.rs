//! Writes the plugin package of a module built for `wasm32-unknown-unknown`.
//!
//! ```text
//! softaux-pack MODULE MANIFEST PACKAGE
//! ```
//!
//! The files of a `presets` directory beside the manifest are the plugin's
//! presets, and go into the package.

use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [module, manifest, package] = &arguments[..] else {
        eprintln!("usage: softaux-pack MODULE MANIFEST PACKAGE");
        return ExitCode::from(2);
    };
    let written = fs::read(module)
        .map_err(|error| format!("reading {module}: {error}"))
        .and_then(|module_bytes| {
            let manifest_bytes =
                fs::read(manifest).map_err(|error| format!("reading {manifest}: {error}"))?;
            let presets = softaux_pack::presets_beside(std::path::Path::new(manifest))?;
            softaux_pack::package(&module_bytes, &manifest_bytes, &presets)
                .map_err(|error| format!("packing {module}: {error}"))
        })
        .and_then(|bytes| {
            fs::write(package, bytes).map_err(|error| format!("writing {package}: {error}"))
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
