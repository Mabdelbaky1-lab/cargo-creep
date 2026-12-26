//! The few things that are read from Cargo.toml and Cargo.lock directly.
//!
//! Cargo itself decides about versions and features. These helpers only look for single lines in files
//! that cargo has written or accepted before.

use std::{collections::BTreeSet, fs, path::Path};

/// The folders that a file names with `path = "..."` or another key, wherever that stands.
pub fn folders<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    for line in text.lines() {
        let mut rest = line;
        while let Some(at) = rest.find(key) {
            let word_starts = !rest[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-');
            rest = &rest[at + key.len()..];
            let value = rest.trim_start().strip_prefix('=').map(str::trim_start);
            let quoted = value.and_then(|value| {
                let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
                value[1..].split(quote).next()
            });
            if let Some(path) = quoted.filter(|path| word_starts && !is_rust_file(path)) {
                found.push(path);
            }
        }
    }
    found
}

fn is_rust_file(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|extension| extension == "rs")
}

pub fn is_workspace(manifest: &str) -> bool {
    manifest.lines().any(|line| line.trim_start().starts_with("[workspace"))
}

/// Whether the package in this folder runs a program of its own while it is built.
pub fn has_build_script(folder: &Path) -> Option<bool> {
    let manifest = fs::read_to_string(folder.join("Cargo.toml")).ok()?;
    let build = in_package(&manifest, "build");
    Some(match build {
        Some(value) => value != "false",
        // Before cargo wrote this line into every published manifest, the file alone was enough.
        None => folder.join("build.rs").is_file(),
    })
}

/// The name and version that a manifest gives its package. The version can stand in the workspace instead.
pub fn name_and_version(manifest: &str) -> Option<(&str, &str)> {
    let text = |key| Some(unquoted(in_package(manifest, key)?));
    Some((text("name")?, text("version").unwrap_or_default()))
}

fn in_package<'a>(manifest: &'a str, key: &str) -> Option<&'a str> {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[package]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| Some(line.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim()))
}

/// When a package uses another one, by the way its manifest is written.
#[derive(Debug, PartialEq, Eq)]
pub enum Opening {
    Always,
    /// The dependency is optional. These features switch it on.
    By(BTreeSet<String>),
    /// The manifest is not at hand, or it does not name the dependency.
    Unknown,
}

struct Dependency {
    /// The name in this manifest, and the real name of the package.
    key: String,
    package: String,
    optional: bool,
}

pub fn opening(manifest: &str, wanted: &str) -> Opening {
    let (dependencies, features) = dependencies_and_features(manifest);
    let uses: Vec<&Dependency> = dependencies.iter().filter(|dependency| dependency.package == wanted).collect();
    if uses.is_empty() {
        return Opening::Unknown;
    }
    if uses.iter().any(|dependency| !dependency.optional) {
        return Opening::Always;
    }
    let keys: BTreeSet<&str> = uses.iter().map(|dependency| dependency.key.as_str()).collect();
    let opens = |value: &String| {
        // `name?/feature` only adds a feature when somebody else has opened the dependency.
        let name = value.split_once('/').map_or(value.as_str(), |(name, _)| name);
        keys.contains(name.strip_prefix("dep:").unwrap_or(name))
    };
    let named = features.iter().filter(|(_, list)| list.iter().any(opens)).map(|(name, _)| name.clone());
    // An optional dependency without `dep:` anywhere is a feature of its own.
    Opening::By(named.chain(keys.iter().map(|key| (*key).to_owned())).collect())
}

type Features = Vec<(String, Vec<String>)>;

fn dependencies_and_features(manifest: &str) -> (Vec<Dependency>, Features) {
    let mut dependencies: Vec<Dependency> = Vec::new();
    let mut features = Features::new();
    let mut section = "";
    for line in manifest.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[').filter(|_| line.ends_with(']') && !line.contains('=')) {
            section = header.trim_end_matches(']');
            // [dependencies.name] and [target.'cfg(unix)'.dependencies.name]. What only tests use does not count.
            if let Some((_, key)) = section.rsplit_once("dependencies.").filter(|_| !section.contains("dev-dependencies")) {
                let key = unquoted(key).to_owned();
                dependencies.push(Dependency { package: key.clone(), key, optional: false });
            }
            continue;
        }
        let assignment = line.split_once('=').map(|(key, value)| (unquoted(key.trim()), value.trim()));
        if section == "features" {
            if let Some((name, _)) = assignment {
                features.push((name.to_owned(), Vec::new()));
            }
            let values = assignment.map_or(line, |(_, value)| value);
            if let Some((_, list)) = features.last_mut() {
                list.extend(values.split('"').skip(1).step_by(2).map(str::to_owned));
            }
        } else if section.contains("dev-dependencies") {
        } else if section.contains("dependencies.") {
            match (dependencies.last_mut(), assignment) {
                // The dependency has another name here than on crates.io.
                (Some(dependency), Some(("package", name))) => unquoted(name).clone_into(&mut dependency.package),
                (Some(dependency), Some(("optional", value))) => dependency.optional = value == "true",
                _ => {}
            }
        } else if let (true, Some((key, value))) = (section.ends_with("dependencies"), assignment) {
            let renamed = value.split_once("package").and_then(|(_, rest)| rest.split('"').nth(1));
            let optional = value.replace(' ', "").contains("optional=true");
            dependencies.push(Dependency { key: key.to_owned(), package: renamed.unwrap_or(key).to_owned(), optional });
        }
    }
    (dependencies, features)
}

fn unquoted(text: &str) -> &str {
    text.trim_matches(|c| c == '"' || c == '\'')
}

/// All packages of a Cargo.lock with their versions.
pub fn locked(lock: &str) -> BTreeSet<(String, String)> {
    let value = |line: &str, key| Some(line.strip_prefix(key)?.strip_prefix(" = \"")?.strip_suffix('"')?.to_owned());
    let mut packages = BTreeSet::new();
    let mut name = None;
    for line in lock.lines().map(str::trim_end) {
        if line == "[[package]]" {
            name = None;
        } else if let Some(text) = value(line, "name") {
            name = Some(text);
        } else if let Some(version) = value(line, "version") {
            packages.extend(name.take().map(|name| (name, version)));
        }
    }
    packages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_folders_but_no_source_files() {
        let manifest = r#"
[lib]
path = "src/lib.rs"
[dependencies]
core = { version = "1", path = "../core" }
xpath = "1"
[dependencies.extra]
path='extra'
"#;
        assert_eq!(folders(manifest, "path"), ["../core", "extra"]);
    }

    #[test]
    fn reads_a_lock_file() {
        let lock = "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"b\"\nversion = \"2.0.0\"\ndependencies = [\n \"a\",\n]\n";
        let packages: Vec<_> = locked(lock).into_iter().collect();
        assert_eq!(packages, [("a".into(), "1.0.0".into()), ("b".into(), "2.0.0".into())]);
    }

    #[test]
    fn knows_which_features_open_a_dependency() {
        let manifest = r#"
[features]
default = ["std"]
std = []
fast = [
    "dep:engine",
    "std",
]
faster = ["engine/turbo"]
polite = ["engine?/quiet"]
short = ["motor"]
[dependencies.engine]
version = "1"
optional = true
[target."cfg(unix)".dependencies.motor]
version = "1"
package = "engine-two"
optional = true
[dependencies]
plain = "1"
extra = { version = "1", package = "engine-three", optional = true }
[dependencies.both]
version = "1"
optional = true
[build-dependencies.both]
version = "1"
[dev-dependencies]
tester = "1"
"#;
        let by = |features: &[&str]| Opening::By(features.iter().map(|feature| (*feature).to_owned()).collect());
        assert_eq!(opening(manifest, "engine"), by(&["engine", "fast", "faster"]));
        assert_eq!(opening(manifest, "engine-two"), by(&["motor", "short"]));
        assert_eq!(opening(manifest, "engine-three"), by(&["extra"]));
        assert_eq!((opening(manifest, "plain"), opening(manifest, "both")), (Opening::Always, Opening::Always));
        assert_eq!((opening(manifest, "tester"), opening(manifest, "motor")), (Opening::Unknown, Opening::Unknown));
    }

    #[test]
    fn only_the_package_part_counts() {
        let manifest = "[package]\nname = \"a\"\nversion = \"1.2.3\"\nbuild = false\n[lib]\nname = \"other\"\nbuild = \"x\"\n";
        assert_eq!(name_and_version(manifest), Some(("a", "1.2.3")));
        assert_eq!(in_package(manifest, "build"), Some("false"));
    }
}
