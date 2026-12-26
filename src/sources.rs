//! Finds the source of a crate on this computer, for the two questions that `cargo tree` does not answer: does
//! it run a program while it is built, and which of its features opens an optional dependency?

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

pub use crate::manifest::Opening;
use crate::{
    cargo::home,
    manifest,
    snapshot::{manifests_below, Snapshot},
    tree::Package,
};

pub struct Sources {
    /// Crates that lie in the project itself, put there by `cargo vendor`.
    vendored: HashMap<(String, String), PathBuf>,
    /// Where cargo unpacks what it downloads.
    registries: Vec<PathBuf>,
    /// Where cargo keeps what comes from git: a folder for each repository, and in it one for each commit.
    repositories: Vec<PathBuf>,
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
        let folders = |of: &[&str]| home().map(|home| folders_in(&of.iter().fold(home, |path, name| path.join(name)))).unwrap_or_default();
        Self { vendored, registries: folders(&["registry", "src"]), repositories: folders(&["git", "checkouts"]) }
    }

    /// None when the source is not at hand.
    pub fn has_build_script(&self, package: &Package) -> Option<bool> {
        manifest::has_build_script(&self.folder(package)?)
    }

    pub fn opening(&self, package: &Package, dependency: &str) -> Opening {
        let manifest = self.folder(package).and_then(|folder| fs::read_to_string(folder.join("Cargo.toml")).ok());
        manifest.map_or(Opening::Unknown, |manifest| manifest::opening(&manifest, dependency))
    }

    fn folder(&self, package: &Package) -> Option<PathBuf> {
        if package.local {
            return package.source.as_ref().map(PathBuf::from);
        }
        if let Some(folder) = self.vendored.get(&(package.name.clone(), package.version.clone())) {
            return Some(folder.clone());
        }
        if let Some((_, commit)) = package.source.as_ref().and_then(|source| source.rsplit_once('#')) {
            return self.checkout_of(&package.name, commit);
        }
        let name = format!("{}-{}", package.name, package.version);
        self.registries.iter().map(|registry| registry.join(&name)).find(|folder| folder.is_dir())
    }

    fn checkout_of(&self, name: &str, commit: &str) -> Option<PathBuf> {
        let is_it = |folder: &PathBuf| {
            let short = folder.file_name().unwrap_or_default().to_string_lossy();
            commit.starts_with(short.as_ref()) || short.starts_with(commit)
        };
        let checkouts = self.repositories.iter().flat_map(|repository| folders_in(repository)).filter(is_it);
        let of_package = |manifest: &PathBuf| {
            fs::read_to_string(manifest).is_ok_and(|text| manifest::name_and_version(&text).is_some_and(|(found, _)| found == name))
        };
        checkouts
            .flat_map(|checkout| manifests_below(&checkout))
            .find(of_package)
            .and_then(|manifest| manifest.parent().map(Path::to_owned))
    }
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect()
}
