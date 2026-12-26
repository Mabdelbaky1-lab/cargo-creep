//! Finds the source of a crate on this computer, for the two questions that `cargo tree` does not answer: does
//! it run a program while it is built, and which of its features opens an optional dependency?

use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::PathBuf,
};

use crate::{cargo::home, manifest, snapshot::Snapshot, tree::Package};

pub struct Sources {
    /// Crates that lie in the project itself, put there by `cargo vendor`.
    vendored: HashMap<(String, String), PathBuf>,
    /// Where cargo unpacks what it downloads.
    registries: Vec<PathBuf>,
}

impl Sources {
    pub fn of(snapshots: &[&Snapshot]) -> Self {
        let mut vendored = HashMap::new();
        for manifest in snapshots.iter().flat_map(|snapshot| snapshot.manifests()) {
            let Some(folder) = manifest.parent().filter(|folder| folder.join(".cargo-checksum.json").is_file()) else { continue };
            let Ok(text) = fs::read_to_string(&manifest) else { continue };
            if let Some((name, version)) = manifest::name_and_version(&text) {
                vendored.insert((name.to_owned(), version.to_owned()), folder.to_owned());
            }
        }
        let unpacked = home().and_then(|home| fs::read_dir(home.join("registry").join("src")).ok());
        Self { vendored, registries: unpacked.into_iter().flatten().flatten().map(|entry| entry.path()).collect() }
    }

    /// None when the source is not at hand, for example for a crate from git.
    pub fn has_build_script(&self, package: &Package) -> Option<bool> {
        manifest::has_build_script(&self.folder(package)?)
    }

    /// The features of a package that open an optional dependency on another one.
    pub fn openers(&self, package: &Package, wanted: &str) -> BTreeSet<String> {
        let manifest = self.folder(package).and_then(|folder| fs::read_to_string(folder.join("Cargo.toml")).ok());
        manifest.map(|manifest| manifest::openers(&manifest, wanted)).unwrap_or_default()
    }

    fn folder(&self, package: &Package) -> Option<PathBuf> {
        if package.local {
            return package.source.as_ref().map(PathBuf::from);
        }
        if let Some(folder) = self.vendored.get(&(package.name.clone(), package.version.clone())) {
            return Some(folder.clone());
        }
        let name = format!("{}-{}", package.name, package.version);
        self.registries.iter().map(|registry| registry.join(&name)).find(|folder| folder.is_dir())
    }
}
