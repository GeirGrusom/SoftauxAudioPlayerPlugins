//! Makes a plugin's `CREDITS.toml`: the works of others it contains.
//!
//! The crates come from Cargo's dependency graph, so the list is that of
//! the build that is packed. What is in the plugin and is not a crate, such
//! as the work a crate was translated from, is named by hand in a
//! `works.toml` beside the plugin's manifest, in the same form.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The target a plugin is built for, which decides what it depends on.
const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// Where Cargo's registry is, as Cargo names it as a crate's source.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// A work a plugin contains, as `CREDITS.toml` has it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    /// Its licence as it states it: an SPDX expression.
    pub licence: String,
    /// Where its source is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// What its licence asks to be kept with a copy.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notice: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    work: Vec<Work>,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// An author as Cargo has it, `Name <address>`, without the address.
fn without_address(author: &str) -> String {
    author
        .split('<')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// Where a crate's source is: its page for this version in the registry,
/// or else what Cargo names as its source.
fn source_of(package: &Value) -> String {
    let source = text(package, "source");
    if source == CRATES_IO {
        format!(
            "https://crates.io/crates/{}/{}",
            text(package, "name"),
            text(package, "version")
        )
    } else {
        source.to_owned()
    }
}

/// The crates built into the package `root`, from what `cargo metadata`
/// printed: every crate reached from it by ordinary dependencies, in name
/// order, without the workspace's own. Dependencies of tests and of build
/// scripts are not in the plugin, and neither is what a procedural macro
/// is built from.
pub fn crates(metadata: &str, root: &str) -> Result<Vec<Work>, String> {
    let metadata: Value = serde_json::from_str(metadata)
        .map_err(|error| format!("the dependency graph is not valid: {error}"))?;
    let packages: BTreeMap<&str, &Value> = list(&metadata, "packages")
        .iter()
        .map(|package| (text(package, "id"), package))
        .collect();
    let nodes: BTreeMap<&str, &Value> = metadata
        .get("resolve")
        .map(|resolve| list(resolve, "nodes"))
        .unwrap_or_default()
        .iter()
        .map(|node| (text(node, "id"), node))
        .collect();
    let start = packages
        .values()
        .find(|package| text(package, "name") == root && package["source"].is_null())
        .map(|package| text(package, "id"))
        .ok_or_else(|| format!("the dependency graph has no package `{root}`"))?;

    let mut reached = BTreeSet::new();
    let mut ahead = vec![start];
    while let Some(id) = ahead.pop() {
        if !reached.insert(id) {
            continue;
        }
        let is_macro = packages.get(id).is_some_and(|package| {
            list(package, "targets").iter().any(|target| {
                list(target, "kind")
                    .iter()
                    .any(|kind| kind.as_str() == Some("proc-macro"))
            })
        });
        if is_macro {
            continue;
        }
        let Some(node) = nodes.get(id) else { continue };
        for dependency in list(node, "deps") {
            let ordinary = list(dependency, "dep_kinds")
                .iter()
                .any(|kind| kind["kind"].is_null());
            if ordinary {
                ahead.push(text(dependency, "pkg"));
            }
        }
    }

    let mut works = Vec::new();
    for package in reached.into_iter().filter_map(|id| packages.get(id)) {
        if package["source"].is_null() {
            continue;
        }
        let (name, version) = (text(package, "name"), text(package, "version"));
        let licence = text(package, "license");
        if licence.is_empty() {
            return Err(format!("{name} {version} states no licence"));
        }
        works.push(Work {
            name: name.to_owned(),
            version: version.to_owned(),
            authors: list(package, "authors")
                .iter()
                .filter_map(Value::as_str)
                .map(without_address)
                .filter(|author| !author.is_empty())
                .collect(),
            licence: licence.to_owned(),
            source: source_of(package),
            notice: String::new(),
        });
    }
    works.sort_by_key(|work| (work.name.to_lowercase(), work.version.clone()));
    Ok(works)
}

/// The works a `works.toml` names, in its order.
pub fn named(file: &str) -> Result<Vec<Work>, String> {
    let file: File =
        toml::from_str(file).map_err(|error| format!("works.toml is not valid: {error}"))?;
    Ok(file.work)
}

/// The text of a `CREDITS.toml` listing `crates` and then `named`. A work
/// named by hand that is also a crate of the list is refused: one of the
/// two would be wrong.
pub fn file(crates: &[Work], named: &[Work]) -> Result<String, String> {
    if let Some(twice) = named
        .iter()
        .find(|work| crates.iter().any(|one| one.name == work.name))
    {
        return Err(format!(
            "works.toml names {}, which is a crate of the plugin and is listed already",
            twice.name
        ));
    }
    let all = File {
        work: crates.iter().chain(named).cloned().collect(),
    };
    toml::to_string(&all).map_err(|error| format!("writing CREDITS.toml: {error}"))
}

/// The name of the Cargo package whose manifest this is the text of.
fn package_name(cargo_toml: &str) -> Option<String> {
    let table: toml::Table = cargo_toml.parse().ok()?;
    Some(table.get("package")?.get("name")?.as_str()?.to_owned())
}

/// The `CREDITS.toml` of the plugin whose `manifest.toml` is at `manifest`:
/// the crates of the Cargo package beside it, and the works of a
/// `works.toml` beside it. `None` for a plugin that contains no work of
/// others.
pub fn beside(manifest: &Path) -> Result<Option<String>, String> {
    let cargo_toml = manifest.with_file_name("Cargo.toml");
    let package = std::fs::read_to_string(&cargo_toml)
        .map_err(|error| format!("reading {}: {error}", cargo_toml.display()))?;
    let package = package_name(&package)
        .ok_or_else(|| format!("{} names no package", cargo_toml.display()))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", WASM_TARGET, "--manifest-path"])
        .arg(&cargo_toml)
        .output()
        .map_err(|error| format!("running cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let crates = crates(&String::from_utf8_lossy(&output.stdout), &package)?;

    let works_toml = manifest.with_file_name("works.toml");
    let named = match std::fs::read_to_string(&works_toml) {
        Ok(text) => named(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(format!("reading {}: {error}", works_toml.display())),
    };
    if crates.is_empty() && named.is_empty() {
        return Ok(None);
    }
    file(&crates, &named).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dependency: the package it is on, and its kind, which is nothing
    /// for an ordinary one.
    type Dependency<'a> = (&'a str, Option<&'a str>);

    /// A package of a graph: its name, whether it comes from the registry,
    /// the kind of its target, and what it depends on.
    type Package<'a> = (&'a str, bool, &'a str, &'a [Dependency<'a>]);

    /// What `cargo metadata` prints for a graph of these packages.
    fn graph(packages: &[Package]) -> String {
        let id = |name: &str| format!("id-of-{name}");
        let listed: Vec<Value> = packages
            .iter()
            .map(|(name, outside, kind, _)| {
                serde_json::json!({
                    "id": id(name),
                    "name": name,
                    "version": "1.0.0",
                    "authors": ["Ada Author <ada@example.org>"],
                    "license": "MIT",
                    "source": if *outside { Value::from(CRATES_IO) } else { Value::Null },
                    "targets": [{ "kind": [kind] }],
                })
            })
            .collect();
        let nodes: Vec<Value> = packages
            .iter()
            .map(|(name, _, _, dependencies)| {
                let deps: Vec<Value> = dependencies
                    .iter()
                    .map(|(to, kind)| {
                        serde_json::json!({ "pkg": id(to), "dep_kinds": [{ "kind": kind }] })
                    })
                    .collect();
                serde_json::json!({ "id": id(name), "deps": deps })
            })
            .collect();
        serde_json::json!({ "packages": listed, "resolve": { "nodes": nodes } }).to_string()
    }

    fn names(works: &[Work]) -> Vec<&str> {
        works.iter().map(|work| work.name.as_str()).collect()
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn crate_of_the_registry_is_listed_with_its_version_authors_licence_and_page() {
        let graph = graph(&[
            ("plugin", false, "cdylib", &[("codec", None)]),
            ("codec", true, "lib", &[]),
        ]);

        assert_eq!(
            crates(&graph, "plugin").unwrap(),
            [Work {
                name: "codec".into(),
                version: "1.0.0".into(),
                authors: vec!["Ada Author".into()],
                licence: "MIT".into(),
                source: "https://crates.io/crates/codec/1.0.0".into(),
                notice: String::new(),
            }]
        );
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn crates_reached_through_a_crate_of_the_workspace_are_listed_in_name_order() {
        let graph = graph(&[
            ("plugin", false, "cdylib", &[("decoder", None)]),
            ("decoder", false, "lib", &[("zeta", None), ("alpha", None)]),
            ("zeta", true, "lib", &[]),
            ("alpha", true, "lib", &[]),
        ]);

        assert_eq!(names(&crates(&graph, "plugin").unwrap()), ["alpha", "zeta"]);
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn crates_of_tests_and_build_scripts_are_left_out_of_the_list() {
        let graph = graph(&[
            (
                "plugin",
                false,
                "cdylib",
                &[
                    ("codec", None),
                    ("checker", Some("dev")),
                    ("maker", Some("build")),
                ],
            ),
            ("codec", true, "lib", &[]),
            ("checker", true, "lib", &[]),
            ("maker", true, "lib", &[]),
        ]);

        assert_eq!(names(&crates(&graph, "plugin").unwrap()), ["codec"]);
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn procedural_macro_is_listed_and_what_it_is_built_from_is_left_out() {
        let graph = graph(&[
            ("plugin", false, "cdylib", &[("derive", None)]),
            ("derive", true, "proc-macro", &[("parser", None)]),
            ("parser", true, "lib", &[]),
        ]);

        assert_eq!(names(&crates(&graph, "plugin").unwrap()), ["derive"]);
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn graph_without_the_plugin_is_refused_naming_the_package() {
        let graph = graph(&[("other", false, "cdylib", &[])]);

        assert_eq!(
            crates(&graph, "plugin"),
            Err("the dependency graph has no package `plugin`".to_owned())
        );
    }

    fn work(name: &str, licence: &str) -> Work {
        Work {
            name: name.into(),
            licence: licence.into(),
            ..Work::default()
        }
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn file_lists_the_crates_and_then_the_works_named_by_hand() {
        let text = file(
            &[work("codec", "MIT")],
            &[work("Reference codec", "BSD-3-Clause")],
        )
        .unwrap();

        assert_eq!(
            named(&text).unwrap(),
            [
                work("codec", "MIT"),
                work("Reference codec", "BSD-3-Clause")
            ]
        );
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn notice_of_several_lines_is_written_so_that_it_reads_back_the_same() {
        let noticed = Work {
            notice: "Copyright 2001 \"Them\"\n\nAll rights reserved.\n".into(),
            ..work("Reference codec", "BSD-3-Clause")
        };

        let text = file(&[], std::slice::from_ref(&noticed)).unwrap();

        assert_eq!(named(&text).unwrap(), [noticed]);
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn work_named_by_hand_that_is_a_crate_of_the_plugin_is_refused_naming_it() {
        let error = file(&[work("codec", "MIT")], &[work("codec", "MIT")]).unwrap_err();

        assert_eq!(
            error,
            "works.toml names codec, which is a crate of the plugin and is listed already"
        );
    }

    // nornheim: SOFT-148/AC9
    #[test]
    fn works_file_with_a_work_that_has_no_licence_is_refused_naming_the_field() {
        let error = named("[[work]]\nname = \"codec\"").unwrap_err();

        assert!(error.contains("licence"), "the whole error: {error}");
    }
}
