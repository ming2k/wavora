use std::path::{Path, PathBuf};

/// One canonicalized filesystem root included in a scan session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScanRoot {
    canonical: PathBuf,
}

impl ScanRoot {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        let canonical = std::fs::canonicalize(&path).unwrap_or(path);
        Self { canonical }
    }

    #[must_use]
    pub fn canonical(&self) -> &Path {
        &self.canonical
    }
}

/// The set of filesystem roots covered by one library scan session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanScope {
    roots: Vec<ScanRoot>,
}

impl ScanScope {
    #[must_use]
    pub fn single(path: impl Into<PathBuf>) -> Self {
        Self {
            roots: vec![ScanRoot::new(path.into())],
        }
    }

    #[must_use]
    pub fn from_roots<I, P>(roots: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        let mut out = Vec::new();
        for root in roots {
            let candidate = ScanRoot::new(root.into());
            if !out.contains(&candidate) {
                out.push(candidate);
            }
        }
        Self { roots: out }
    }

    #[must_use]
    pub fn roots(&self) -> &[ScanRoot] {
        &self.roots
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    #[must_use]
    pub fn contains_path(&self, path: &Path) -> bool {
        self.roots
            .iter()
            .any(|root| path.starts_with(root.canonical()))
    }
}

impl From<PathBuf> for ScanScope {
    fn from(path: PathBuf) -> Self {
        Self::single(path)
    }
}

impl From<&Path> for ScanScope {
    fn from(path: &Path) -> Self {
        Self::single(path.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_scope_deduplicates_roots_and_checks_containment() {
        let scope = ScanScope::from_roots(["/music/a", "/music/b", "/music/a"]);
        assert_eq!(scope.roots().len(), 2);
        assert!(!scope.is_empty());
        assert!(scope.contains_path(Path::new("/music/a/album/track.flac")));
        assert!(scope.contains_path(Path::new("/music/b/song.mp3")));
        assert!(!scope.contains_path(Path::new("/other/song.mp3")));
    }
}
