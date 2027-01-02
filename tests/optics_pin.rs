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
fn ui_uses_one_graphics_entry_point() {
    let ui = read("crates/wavora-ui/Cargo.toml");
    let graphics: Vec<_> = ui["dependencies"]
        .as_table()
        .unwrap()
        .keys()
        .filter(|name| name.starts_with("optics-") || name.starts_with("portico-"))
        .map(String::as_str)
        .collect();
    assert_eq!(graphics, ["portico-app"]);
}

#[test]
fn graphics_dependencies_share_their_sdk_pin_and_link_statically() {
    let manifest = read("Cargo.toml");
    let deps = &manifest["workspace"]["dependencies"];
    for (name, git) in [("optics-gfx", OPTICS), ("portico-app", PORTICO)] {
        assert_eq!(deps[name]["git"].as_str(), Some(git));
        assert!(
            deps[name]["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("static")),
            "{name}"
        );
    }
    assert_eq!(deps["optics-build"]["rev"], deps["optics-gfx"]["rev"]);
    assert_eq!(deps["optics-build"]["git"].as_str(), Some(OPTICS));
    assert_eq!(
        deps["optics-build"]["version"],
        deps["optics-gfx"]["version"]
    );
    assert_eq!(deps["portico-build"]["tag"], deps["portico-app"]["tag"]);
    assert_eq!(deps["portico-build"]["git"].as_str(), Some(PORTICO));
}

#[test]
fn each_sdk_resolves_once_from_its_pinned_source_or_local_checkout() {
    let manifest = read("Cargo.toml");
    let deps = &manifest["workspace"]["dependencies"];
    let lock = read("Cargo.lock");
    let config = if Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".cargo/config.toml")
        .exists()
    {
        read(".cargo/config.toml")
    } else {
        read(".cargo/local.toml.example")
    };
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
            spec["version"]
                .as_str()
                .unwrap()
                .trim_start_matches(">=")
                .split(',')
                .next()
                .unwrap()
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

            let source = pkg.get("source").and_then(toml::Value::as_str);
            sources.insert(source);
            if let Some(source) = source {
                assert_eq!(pkg["version"].as_str(), Some(release), "{name}");
                let commit = source
                    .strip_prefix(&format!("git+{git}?{pin}={reference}#"))
                    .expect("unexpected Git source");
                if pin == "rev" {
                    assert_eq!(commit, reference);
                }
            } else {
                // Portico's other components are relative path dependencies.
                let entry = if git == PORTICO { "portico-app" } else { name };
                let path = config["patch"][git][entry]["path"].as_str().unwrap();
                let manifest = read(&format!("{path}/../../Cargo.toml"));
                let version = &manifest["workspace"]["package"]["version"];
                assert_eq!(pkg["version"], *version, "local SDK drift for {name}");
            }
        }
        assert!(expected.is_empty(), "missing packages: {expected:?}");
        assert_eq!(sources.len(), 1, "mixed {sdk} sources: {sources:?}");
    }
}
