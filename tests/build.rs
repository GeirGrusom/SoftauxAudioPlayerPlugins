//! Builds the plugins for WebAssembly and packs each into its plugin
//! package, written to `OUT_DIR` and embedded by `src/lib.rs`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// Package, directory under the repository, module Cargo builds, the name
/// of the package file, and the flags the compiler is given for it, which
/// are those `ci/pack-plugin.sh` gives it.
const PLUGINS: [(&str, &str, &str, &str, &str); 9] = [
    (
        "softaux-flac-plugin",
        "flac",
        "softaux_flac_plugin",
        "flac-decoder",
        "",
    ),
    (
        "softaux-dsd-plugin",
        "dsd",
        "softaux_dsd_plugin",
        "dsd-decoder",
        // Its filters are sums of products, four at a time with
        // WebAssembly's vector instructions.
        "-Ctarget-feature=+simd128",
    ),
    (
        "softaux-mp3-plugin",
        "mp3",
        "softaux_mp3_plugin",
        "mp3-decoder",
        "",
    ),
    (
        "softaux-opus-plugin",
        "opus",
        "softaux_opus_plugin",
        "opus-decoder",
        "",
    ),
    (
        "softaux-wav-plugin",
        "wav",
        "softaux_wav_plugin",
        "wav-decoder",
        "",
    ),
    (
        "softaux-equalizer-plugin",
        "equalizer",
        "softaux_equalizer_plugin",
        "equalizer",
        "",
    ),
    (
        "softaux-spectrum-plugin",
        "spectrum",
        "softaux_spectrum_plugin",
        "spectrum-analyser",
        "",
    ),
    (
        "softaux-scenes-plugin",
        "scenes",
        "softaux_scenes_plugin",
        "scenes",
        "",
    ),
    (
        "softaux-tempo-plugin",
        "tempo",
        "softaux_tempo_plugin",
        "tempo-and-pitch",
        // Its transforms are most of its work, and with WebAssembly's
        // vector instructions they take about two thirds of the time.
        "-Ctarget-feature=+simd128",
    ),
];

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("set by Cargo"));
    let repository = manifest_dir.join("..");
    for input in [
        "Cargo.toml",
        "Cargo.lock",
        "wit",
        "dsd",
        "flac",
        "mp3",
        "opus",
        "spectrum",
        "scenes",
        "equalizer",
        "tempo",
        "support",
        "wav",
    ] {
        println!(
            "cargo::rerun-if-changed={}",
            repository.join(input).display()
        );
    }

    // A target directory of its own, inside the workspace's, so this build
    // and the one that runs it never wait on each other's lock.
    let target_dir = repository.join("target").join("plugins");
    for (package, directory, module_name, file_name, flags) in PLUGINS {
        let cargo = env::var_os("CARGO").expect("set by Cargo");
        let status = Command::new(cargo)
            .current_dir(&repository)
            .args(["build", "--release", "--locked", "--target", WASM_TARGET])
            .args(["--package", package, "--target-dir"])
            .arg(&target_dir)
            // The plugin is built the same way whatever is being done to
            // the crate that embeds it.
            .env("RUSTFLAGS", flags)
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("CARGO_BUILD_TARGET")
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .status()
            .expect("running cargo to build the plugin");
        assert!(status.success(), "building {package} failed");

        let module_path = target_dir
            .join(WASM_TARGET)
            .join("release")
            .join(format!("{module_name}.wasm"));
        let module = fs::read(&module_path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", module_path.display()));
        let manifest_path = repository.join(directory).join("plugin/manifest.toml");
        let manifest = fs::read(&manifest_path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", manifest_path.display()));
        let presets = softaux_pack::presets_beside(&manifest_path)
            .unwrap_or_else(|error| panic!("the presets of {package}: {error}"));
        let credits = softaux_pack::credits::beside(&manifest_path)
            .unwrap_or_else(|error| panic!("the credits of {package}: {error}"));
        let packed = softaux_pack::package(
            &module,
            &manifest,
            credits.as_deref().map(str::as_bytes),
            &presets,
        )
        .unwrap_or_else(|error| panic!("packing {package}: {error}"));
        fs::write(out_dir.join(format!("{file_name}.softaux-plugin")), packed)
            .expect("writing the package");
    }
}
