//! What cargo itself says about a project: every package that takes part in a build, the features that are
//! on, and who asked for each of them.
//!
//! All of it comes from `cargo tree`, which decides exactly as a build does. Nothing is worked out a second
//! time here.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{
    cargo::{ask, cargo},
    cli::Options,
    problem::{Problem, Result},
    snapshot::Snapshot,
};

/// Stands between the parts of a line. Cargo takes control characters out of its output.
const BETWEEN: &str = " ;; ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// Where it comes from, when that is not crates.io.
    pub source: Option<String>,
    pub licence: String,
    pub features: BTreeSet<String>,
    pub proc_macro: bool,
    /// It lies in a folder on this computer, so it is part of the project.
    pub local: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Node {
    Package(usize),
    Feature(usize, String),
}

impl Node {
    pub fn package(&self) -> usize {
        match self {
            Node::Package(package) | Node::Feature(package, _) => *package,
        }
    }
}

#[derive(Debug, Default)]
pub struct Graph {
    pub packages: Vec<Package>,
    /// Who asks for a package or a feature.
    parents: BTreeMap<Node, BTreeSet<Node>>,
}

impl Graph {
    pub fn parents(&self, node: &Node) -> impl Iterator<Item = &Node> {
        self.parents.get(node).into_iter().flatten()
    }

    pub fn has(&self, node: &Node) -> bool {
        match node {
            Node::Package(package) => *package < self.packages.len(),
            Node::Feature(package, feature) => self.packages[*package].features.contains(feature) || self.parents.contains_key(node),
        }
    }

    /// Reads the answers of two calls of cargo tree: the packages alone, and with their features.
    fn from_text(packages: &str, features: &str) -> Result<Self> {
        let mut graph = Self::default();
        let mut index = HashMap::new();
        let direct = graph.read_packages(&lines(packages)?, &mut index);
        graph.read_features(&lines(features)?, &mut index, &direct)?;
        Ok(graph)
    }

    fn package<'a>(&mut self, line: &Text<'a>, index: &mut HashMap<&'a str, usize>) -> Option<usize> {
        let Text::Package { name, features, licence } = line else { return None };
        let package = *index.entry(name).or_insert_with(|| {
            self.packages.push(describe(name, licence));
            self.packages.len() - 1
        });
        // The same package can be built twice, for this computer and for the target. What is on in one is on.
        self.packages[package].features.extend(features.split(',').filter(|f| !f.is_empty()).map(str::to_owned));
        Some(package)
    }

    /// Which package depends on which other ones.
    fn read_packages<'a>(&mut self, lines: &[Line<'a>], index: &mut HashMap<&'a str, usize>) -> BTreeMap<usize, BTreeSet<usize>> {
        let mut direct = BTreeMap::<_, BTreeSet<_>>::new();
        let mut way = Vec::new();
        for line in lines {
            let Some(package) = self.package(&line.text, index) else { continue };
            way.truncate(line.depth);
            if let Some(parent) = way.last() {
                direct.entry(*parent).or_default().insert(package);
            }
            way.push(package);
        }
        direct
    }

    fn read_features<'a>(
        &mut self,
        lines: &[Line<'a>],
        index: &mut HashMap<&'a str, usize>,
        direct: &BTreeMap<usize, BTreeSet<usize>>,
    ) -> Result<()> {
        let mut way: Vec<Node> = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            way.truncate(line.depth);
            let parent = way.last().cloned();
            let node = match &line.text {
                package @ Text::Package { .. } => self.package(package, index).map(Node::Package),
                Text::Feature { name, feature } => {
                    let package = if line.seen {
                        self.seen_before(name, feature, parent.as_ref(), direct)
                    } else {
                        // A feature that is spelled out names its package on one of the next lines.
                        lines[at + 1..]
                            .iter()
                            .take_while(|below| below.depth > line.depth)
                            .filter(|below| below.depth == line.depth + 1)
                            .find(|below| below.is_package(name))
                            .and_then(|below| self.package(&below.text, index))
                    };
                    package.map(|package| Node::Feature(package, (*feature).to_owned()))
                }
            };
            let node = node.ok_or_else(|| unknown(line.whole))?;
            let parents = self.parents.entry(node.clone()).or_default();
            parents.extend(parent);
            way.push(node);
        }
        Ok(())
    }

    /// Cargo spells out a feature once and then only repeats its name, without the version of the package.
    /// That matters when two versions take part: then it is the one that the parent depends on.
    fn seen_before(&self, name: &str, feature: &str, parent: Option<&Node>, direct: &BTreeMap<usize, BTreeSet<usize>>) -> Option<usize> {
        let known: Vec<usize> = (0..self.packages.len())
            .filter(|package| self.packages[*package].name == name)
            .filter(|package| self.parents.contains_key(&Node::Feature(*package, feature.to_owned())))
            .collect();
        let near = |package: &&usize| match parent {
            Some(Node::Feature(own, _)) if own == *package => true,
            Some(parent) => direct.get(&parent.package()).is_some_and(|below| below.contains(*package)),
            None => false,
        };
        known.iter().find(near).or(known.first()).copied()
    }
}

struct Line<'a> {
    whole: &'a str,
    depth: usize,
    text: Text<'a>,
    /// It was spelled out further up.
    seen: bool,
}

enum Text<'a> {
    Package { name: &'a str, features: &'a str, licence: &'a str },
    Feature { name: &'a str, feature: &'a str },
}

impl Line<'_> {
    fn is_package(&self, wanted: &str) -> bool {
        matches!(self.text, Text::Package { name, .. } if name.split(' ').next() == Some(wanted))
    }
}

fn lines(text: &str) -> Result<Vec<Line<'_>>> {
    text.lines().filter(|line| !line.is_empty()).map(|whole| line(whole).ok_or_else(|| unknown(whole))).collect()
}

/// `2serde feature "derive" (*)` or `3serde v1.0.0 ;; default,std ;; MIT`
fn line(whole: &str) -> Option<Line<'_>> {
    let digits = whole.len() - whole.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (depth, rest) = whole.split_at(digits);
    let (rest, seen) = rest.strip_suffix(" (*)").map_or((rest, false), |rest| (rest, true));
    let text = if let Some((name, about)) = rest.split_once(BETWEEN) {
        let (features, licence) = about.split_once(BETWEEN)?;
        Text::Package { name, features, licence }
    } else {
        let rest = rest.strip_suffix(" (command-line)").unwrap_or(rest);
        let (name, feature) = rest.split_once(" feature \"")?;
        Text::Feature { name, feature: feature.strip_suffix('"')? }
    };
    Some(Line { whole, depth: depth.parse().ok()?, text, seen })
}

/// `serde_derive v1.0.0 (proc-macro)`, `app v0.1.0 (/home/me/app)` or `lib v0.1.0 (https://host/lib?branch=main#1a2b3c4d)`
fn describe(text: &str, licence: &str) -> Package {
    let (text, proc_macro) = text.strip_suffix(" (proc-macro)").map_or((text, false), |text| (text, true));
    let (name_and_version, source) = match text.split_once(" (") {
        Some((front, source)) => (front, Some(source.strip_suffix(')').unwrap_or(source).to_owned())),
        None => (text, None),
    };
    let (name, version) = name_and_version.split_once(" v").unwrap_or((name_and_version, ""));
    let local = source.as_deref().is_some_and(|source| !source.contains("://") && !source.starts_with("registry "));
    Package {
        name: name.to_owned(),
        version: version.to_owned(),
        source,
        licence: licence.to_owned(),
        features: BTreeSet::new(),
        proc_macro,
        local,
    }
}

fn unknown(line: &str) -> Problem {
    Problem::new(format!(
        "cargo tree printed a line that this version of cargo creep does not understand:\n  {line}\n\
         Please report it, so that nobody gets a wrong answer: {}/issues",
        env!("CARGO_PKG_REPOSITORY")
    ))
}

/// What a build of this copy would use.
pub fn read(snapshot: &Snapshot, options: &Options) -> Result<Graph> {
    let kinds = if options.tests { "normal,build,dev" } else { "normal,build" };
    let packages = tree(snapshot, options, kinds)?;
    let features = tree(snapshot, options, &format!("features,{kinds}"))?;
    Graph::from_text(&packages, &features)
}

fn tree(snapshot: &Snapshot, options: &Options, edges: &str) -> Result<String> {
    let mut command = cargo(snapshot.folder());
    command.args(["tree", "--prefix", "depth", "--color", "never", "--edges", edges]);
    command.args(["--format", &["{p}", "{f}", "{l}"].join(BETWEEN)]);
    command.arg("--manifest-path").arg(snapshot.manifest()).args(&options.selection);
    ask(command.args(options.offline.then_some("--offline")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKAGES: &str = "\
0app v0.1.0 (/work/app) ;;  ;; MIT
1old v1.0.0 ;; default ;; MIT
2pool v1.0.0 ;; default,full ;; MIT
1new v1.0.0 ;; default ;; MIT
2pool v2.0.0 ;; default ;; MIT/Apache-2.0
";
    const FEATURES: &str = "\
0app v0.1.0 (/work/app) ;;  ;; MIT
1new feature \"default\"
2new v1.0.0 ;; default ;; MIT
3pool feature \"default\"
4pool v2.0.0 ;; default ;; MIT/Apache-2.0
1old feature \"default\"
2old v1.0.0 ;; default ;; MIT
3pool feature \"full\"
4pool v1.0.0 ;; default,full ;; MIT
4pool feature \"default\"
5pool v1.0.0 ;; default,full ;; MIT
3pool feature \"default\" (*)
";

    fn graph() -> Graph {
        Graph::from_text(PACKAGES, FEATURES).unwrap()
    }

    fn find(graph: &Graph, name: &str, version: &str) -> usize {
        graph.packages.iter().position(|p| p.name == name && p.version == version).unwrap()
    }

    #[test]
    fn knows_the_packages_and_their_features() {
        let graph = graph();
        let pool = &graph.packages[find(&graph, "pool", "1.0.0")];
        assert!(pool.features.contains("full") && !pool.local && pool.source.is_none());
        assert!(graph.packages[find(&graph, "app", "0.1.0")].local);
    }

    #[test]
    fn a_repeated_feature_belongs_to_the_version_that_the_parent_uses() {
        let graph = graph();
        let (old, new) = (find(&graph, "old", "1.0.0"), find(&graph, "new", "1.0.0"));
        let asks = |version| {
            let node = Node::Feature(find(&graph, "pool", version), "default".into());
            graph.parents(&node).map(Node::package).collect::<Vec<_>>()
        };
        assert!(asks("1.0.0").contains(&old) && !asks("1.0.0").contains(&new));
        assert_eq!(asks("2.0.0"), [new]);
    }

    #[test]
    fn reads_every_kind_of_package() {
        let git = describe("lib v0.1.0 (https://host/lib?branch=main#1a2b3c4d)", "MIT");
        assert_eq!((git.name.as_str(), git.local), ("lib", false));
        let derive = describe("some_derive v1.0.0 (proc-macro)", "MIT");
        assert!(derive.proc_macro && derive.source.is_none());
        let own = describe("own_derive v1.0.0 (/work/own (copy)) (proc-macro)", "");
        assert!(own.proc_macro && own.local);
    }

    #[test]
    fn a_line_that_is_not_understood_is_an_error() {
        assert!(Graph::from_text(PACKAGES, "0something else entirely\n").is_err());
        assert!(Graph::from_text(PACKAGES, "0lost feature \"x\"\n").is_err());
    }
}
