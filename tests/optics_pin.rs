//! Release and sibling builds follow the same Optics ABI floor (ADR-0005).

use std::collections::BTreeSet;
use std::path::Path;
use toml::Table;
use wavora_ui::runner::MINIMUM_LINKED_OPTICS;

const OPTICS_GIT: &str = "https://github.com/ming2k/optics";
const WRAPPERS: [&str; 4] = ["optics-app", "optics-gfx", "optics-ui", "optics-window"];

fn read(relative: &str) -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        .parse()
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

fn version(value: &str) -> (u32, u32, u32) {
    let mut parts = value
        .split('.')
        .map(|s| s.parse().expect("numeric version"));
    let tuple = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    assert!(parts.next().is_none(), "invalid release version {value}");
    tuple
}

#[test]
fn optics_dependencies_share_one_release_tag_and_static_feature() {
    let manifest = read("Cargo.toml");
    let dependencies = manifest["workspace"]["dependencies"].as_table().unwrap();
    let mut wrappers = BTreeSet::new();
    let mut tags = BTreeSet::new();
    for (name, spec) in dependencies {
        if name.starts_with("optics-")
            || spec.get("git").and_then(toml::Value::as_str) == Some(OPTICS_GIT)
        {
            assert_eq!(spec["git"].as_str(), Some(OPTICS_GIT), "{name}");
            tags.insert(spec["tag"].as_str().unwrap());
            if name == "optics-build" {
                continue;
            }
            wrappers.insert(name.as_str());
            assert!(
                spec["features"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|f| f.as_str() == Some("static")),
                "{name} needs static linking"
            );
        }
    }
    assert!(dependencies.contains_key("optics-build"));
    assert_eq!(wrappers, BTreeSet::from(WRAPPERS));
    assert_eq!(tags.len(), 1, "mixed Optics releases: {tags:?}");
    let tag = tags.first().unwrap();
    assert!(
        version(tag.strip_prefix('v').unwrap()) >= MINIMUM_LINKED_OPTICS,
        "{tag} is older than the runtime ABI floor {MINIMUM_LINKED_OPTICS:?}"
    );
}

#[test]
fn locked_optics_packages_share_one_source_and_version() {
    let manifest = read("Cargo.toml");
    let tag = manifest["workspace"]["dependencies"]["optics-app"]["tag"]
        .as_str()
        .unwrap();
    let local = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".cargo/config.toml")
        .exists()
        && read(".cargo/config.toml")
            .get("patch")
            .and_then(|patch| patch.get(OPTICS_GIT))
            .is_some();
    let lock = read("Cargo.lock");
    let mut expected = BTreeSet::from(["optics-build".to_owned()]);
    for name in WRAPPERS {
        expected.insert(name.to_owned());
        expected.insert(format!("{name}-sys"));
    }
    let mut resolutions = BTreeSet::new();
    for package in lock["package"].as_array().unwrap() {
        let name = package["name"].as_str().unwrap();
        if name.starts_with("optics-") {
            assert!(expected.remove(name), "unexpected or duplicate {name}");
            resolutions.insert((
                package["version"].as_str().unwrap(),
                package.get("source").and_then(toml::Value::as_str),
            ));
        }
    }
    assert!(expected.is_empty(), "missing Optics packages: {expected:?}");
    assert_eq!(
        resolutions.len(),
        1,
        "mixed Optics resolutions: {resolutions:?}"
    );
    let &(release, source) = resolutions.first().unwrap();
    assert!(version(release) >= MINIMUM_LINKED_OPTICS);
    match source {
        Some(source) => {
            assert_eq!(tag, format!("v{release}"));
            assert!(
                source.starts_with(&format!("git+{OPTICS_GIT}?tag={tag}#")),
                "unexpected source {source}"
            );
        }
        None => assert!(local, "path dependencies require the sibling Optics patch"),
    }
}
