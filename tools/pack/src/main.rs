//! Writes the plugin package of a module built for `wasm32-unknown-unknown`.
//!
//! ```text
//! softaux-pack MODULE MANIFEST PACKAGE
//! ```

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
            softaux_pack::package(&module_bytes, &manifest_bytes)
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
