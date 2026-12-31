//! The two SDKs version independently. A second Optics source would split
//! the native gfx handles passed across the Portico callback boundary.
use std::collections::BTreeSet;
use std::path::Path;
use toml::Table;
use wavora_ui::runner::{MINIMUM_LINKED_OPTICS, MINIMUM_LINKED_PORTICO};

const OPTICS: &str = "https://github.com/formastack/optics";
const PORTICO: &str = "https://github.com/formastack/portico";

fn read(relative: &str) -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        .parse()
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

#[test]
fn graphics_dependencies_share_their_sdk_pin_and_link_statically() {
    let manifest = read("Cargo.toml");
    let deps = &manifest["workspace"]["dependencies"];
    for (name, git, pin) in [
        ("optics-gfx", OPTICS, "rev"),
        ("portico-app", PORTICO, "tag"),
        ("portico-ui", PORTICO, "tag"),
        ("portico-window", PORTICO, "tag"),
    ] {
        let reference = if git == OPTICS {
            "optics-build"
        } else {
            "portico-app"
        };
        assert_eq!(deps[name]["git"].as_str(), Some(git));
        assert_eq!(deps[name][pin], deps[reference][pin]);
        assert!(
            deps[name]["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("static")),
            "{name}"
        );
    }
    assert_eq!(deps["optics-build"]["git"].as_str(), Some(OPTICS));
    assert_eq!(
        deps["optics-build"]["version"],
        deps["optics-gfx"]["version"]
    );
}

#[test]
fn each_sdk_resolves_once_from_its_pinned_source_or_local_checkout() {
    let manifest = read("Cargo.toml");
    let deps = &manifest["workspace"]["dependencies"];
    let lock = read("Cargo.lock");
    let config = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".cargo/config.toml")
        .exists()
        .then(|| read(".cargo/config.toml"));
    for (sdk, git, pin, spec, floor, components) in [
        (
            "optics",
            OPTICS,
            "rev",
            &deps["optics-build"],
            MINIMUM_LINKED_OPTICS,
            &["build", "gfx", "gfx-sys"][..],
        ),
        (
            "portico",
            PORTICO,
            "tag",
            &deps["portico-app"],
            MINIMUM_LINKED_PORTICO,
            &[
                "build",
                "app",
                "app-sys",
                "render-sys",
                "ui",
                "ui-sys",
                "window",
                "window-sys",
            ][..],
        ),
    ] {
        let mut expected: BTreeSet<_> = components.iter().map(|c| format!("{sdk}-{c}")).collect();
        let reference = spec[pin].as_str().unwrap();
        let release = if pin == "rev" {
            spec["version"].as_str().unwrap().strip_prefix('=').unwrap()
        } else {
            reference.strip_prefix('v').unwrap()
        };
        let parts: Vec<u32> = release.split('.').map(|s| s.parse().unwrap()).collect();
        assert_eq!(parts.len(), 3);
        assert!((parts[0], parts[1], parts[2]) >= floor);
        let mut sources = BTreeSet::new();
        for pkg in lock["package"].as_array().unwrap() {
            let name = pkg["name"].as_str().unwrap();
            if !name.starts_with(&format!("{sdk}-")) {
                continue;
            }
            assert!(expected.remove(name), "unexpected or duplicate {name}");
            assert_eq!(pkg["version"].as_str(), Some(release), "{name}");
            let source = pkg.get("source").and_then(toml::Value::as_str);
            sources.insert(source);
            if let Some(source) = source {
                let commit = source
                    .strip_prefix(&format!("git+{git}?{pin}={reference}#"))
                    .expect("unexpected Git source");
                if pin == "rev" {
                    assert_eq!(commit, reference);
                }
            } else {
                assert!(
                    config
                        .as_ref()
                        .and_then(|cfg| cfg.get("patch")?.get(git)?.get(name)?.get("path"))
                        .is_some(),
                    "missing local patch for {name}"
                );
            }
        }
        assert!(expected.is_empty(), "missing packages: {expected:?}");
        assert_eq!(sources.len(), 1, "mixed {sdk} sources: {sources:?}");
    }
}
