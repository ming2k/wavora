//! Pin discipline for the Optics graphics stack (ADR-0005).
//!
//! The workspace declares its Optics crates against one release tag on
//! `https://github.com/ming2k/optics` with `features = ["static"]`, and
//! `Cargo.lock` reproduces that exact version across all wrappers and `-sys`
//! siblings.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// The one Git remote every Optics dependency must name.
const OPTICS_GIT: &str = "https://github.com/ming2k/optics";

/// Packages the lockfile must resolve together at the adopted Optics release.
const OPTICS_PACKAGES: [&str; 9] = [
    "optics-app",
    "optics-app-sys",
    "optics-build",
    "optics-gfx",
    "optics-gfx-sys",
    "optics-ui",
    "optics-ui-sys",
    "optics-window",
    "optics-window-sys",
];

/// The Optics dependencies the workspace manifest itself declares.
const DECLARED_DEPENDENCIES: [&str; 4] = ["optics-app", "optics-gfx", "optics-ui", "optics-window"];

/// Lowest Optics release this workspace's presentation path is written against.
const ADOPTED_OPTICS_VERSION: (u32, u32, u32) = (0, 0, 119);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(relative: &str) -> String {
    let path = repo_root().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// One `git = "…optics…"` dependency declared in the workspace manifest.
#[derive(Debug)]
struct Pin {
    dependency: String,
    reference_kind: String,
    reference: String,
    has_static_feature: bool,
}

fn quoted(text: &str, key: &str) -> Option<String> {
    let prefix = format!("{key} = \"");
    let rest = &text[text.find(&prefix)? + prefix.len()..];
    Some(rest[..rest.find('"')?].to_owned())
}

fn declared_pins(manifest: &str) -> Vec<Pin> {
    manifest
        .lines()
        .filter_map(|line| {
            let (dependency, body) = line.split_once(" = {")?;
            if !body.contains(&format!("git = \"{OPTICS_GIT}\"")) {
                return None;
            }
            let reference_kind = ["tag", "rev", "branch"]
                .into_iter()
                .find(|kind| body.contains(&format!("{kind} = \"")))?
                .to_owned();
            Some(Pin {
                dependency: dependency.trim().to_owned(),
                reference: quoted(body, &reference_kind).unwrap_or_default(),
                reference_kind,
                has_static_feature: body.contains("features = [\"static\"]"),
            })
        })
        .collect()
}

#[derive(Debug)]
struct LockedPackage {
    name: String,
    version: String,
    source: Option<String>,
}

fn locked_packages(lockfile: &str) -> Vec<LockedPackage> {
    lockfile
        .split("[[package]]")
        .skip(1)
        .map(|block| {
            let field = |key: &str| {
                block
                    .lines()
                    .find_map(|line| Some(line.strip_prefix(key)?.strip_prefix(" = ")?.to_owned()))
                    .map(|value| value.trim_matches('"').to_owned())
            };
            LockedPackage {
                name: field("name").unwrap_or_default(),
                version: field("version").unwrap_or_default(),
                source: field("source"),
            }
        })
        .collect()
}

fn parse_version(version: &str) -> (u32, u32, u32) {
    let mut parts = version
        .trim_start_matches('v')
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or_default());
    (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    )
}

/// Whether the worktree resolves the sibling Optics checkout through a local
/// `[patch]`. `.cargo/config.toml` is gitignored, so this is developer state,
/// never repository state.
fn local_patch_active() -> bool {
    std::fs::read_to_string(repo_root().join(".cargo/config.toml"))
        .is_ok_and(|text| text.contains(&format!("[patch.\"{OPTICS_GIT}\"]")))
}

/// The one tag every Optics dependency names.
fn declared_ref() -> String {
    let pins = declared_pins(&read("Cargo.toml"));
    let references: BTreeSet<&str> = pins.iter().map(|pin| pin.reference.as_str()).collect();
    references.iter().next().map_or_else(
        || panic!("no Optics Git dependency in Cargo.toml"),
        |reference| (*reference).to_owned(),
    )
}

fn locked<'a>(name: &str, packages: &'a [LockedPackage]) -> &'a LockedPackage {
    packages
        .iter()
        .find(|package| package.name == name)
        .unwrap_or_else(|| panic!("Cargo.lock has no `{name}` package"))
}

#[test]
fn optics_dependencies_share_one_release_tag_and_static_feature() {
    let pins = declared_pins(&read("Cargo.toml"));

    let mut dependencies: Vec<&str> = pins.iter().map(|pin| pin.dependency.as_str()).collect();
    dependencies.sort_unstable();
    assert_eq!(
        dependencies, DECLARED_DEPENDENCIES,
        "the workspace must declare exactly the Optics crates Wavora uses, once each"
    );

    for pin in &pins {
        assert_eq!(
            pin.reference_kind, "tag",
            "`{}` must pin a release tag, not a {}",
            pin.dependency, pin.reference_kind
        );
        assert!(
            pin.has_static_feature,
            "`{}` must enable `features = [\"static\"]` for canonical static builds",
            pin.dependency
        );
    }

    let references: BTreeSet<&str> = pins.iter().map(|pin| pin.reference.as_str()).collect();
    assert_eq!(
        references.len(),
        1,
        "all Optics crates must share one release tag: {references:?}"
    );

    let tag = declared_ref();
    assert!(
        parse_version(&tag) >= ADOPTED_OPTICS_VERSION,
        "the pinned Optics tag `{tag}` is older than {}.{}.{}",
        ADOPTED_OPTICS_VERSION.0,
        ADOPTED_OPTICS_VERSION.1,
        ADOPTED_OPTICS_VERSION.2
    );
}

#[test]
fn committed_lockfile_reproduces_the_declared_ref() {
    let tag = declared_ref();
    let expected_prefix = format!("git+{OPTICS_GIT}?tag={tag}#");
    let packages = locked_packages(&read("Cargo.lock"));

    let observed: Vec<(&str, Option<String>)> = OPTICS_PACKAGES
        .iter()
        .map(|name| (*name, locked(name, &packages).source.clone()))
        .collect();

    if local_patch_active() {
        for (name, source) in observed {
            assert!(
                source
                    .as_deref()
                    .is_none_or(|source| source.starts_with(&expected_prefix)),
                "`{name}` resolves from {source:?}, not the pinned Optics tag {tag}"
            );
        }
        return;
    }

    let mut absent = Vec::new();
    for (name, source) in observed {
        match source {
            Some(source) if source.starts_with(&expected_prefix) => {}
            Some(source) => panic!(
                "`{name}` resolves from {source}, not the pinned Optics tag {tag} — re-resolve Cargo.lock against the manifest pin"
            ),
            None => absent.push(name),
        }
    }
    assert!(
        absent.is_empty(),
        "Cargo.lock lost the git source for {absent:?} while no local `[patch]` explains it"
    );
}

#[test]
fn lockfile_resolves_every_optics_package_at_the_adopted_release() {
    let packages = locked_packages(&read("Cargo.lock"));

    let mut versions = BTreeSet::new();
    for name in OPTICS_PACKAGES {
        let package = locked(name, &packages);
        versions.insert(package.version.as_str());
        let version = parse_version(&package.version);
        assert!(
            version >= ADOPTED_OPTICS_VERSION,
            "`{name}` resolved to {}, older than the adopted Optics release {}.{}.{}",
            package.version,
            ADOPTED_OPTICS_VERSION.0,
            ADOPTED_OPTICS_VERSION.1,
            ADOPTED_OPTICS_VERSION.2
        );
    }

    assert_eq!(
        versions.len(),
        1,
        "the Optics wrappers and their -sys siblings ship as one release and must resolve together: {versions:?}"
    );
}
