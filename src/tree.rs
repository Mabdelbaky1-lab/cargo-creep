//! What cargo itself says about a project: every package that takes part in a build, the features that are
//! on, and who asks for each of them.
//!
//! All of it comes from `cargo tree`, which decides exactly as a build does. Nothing is worked out a second
//! time here.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{
    cargo::ask,
    cli::Options,
    manifest,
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
    /// It stands in Cargo.lock, but this build does not use it: only tests or other platforms do.
    pub outside: bool,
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
    /// The number of a package by the way cargo writes it.
    index: HashMap<String, usize>,
    /// Who asks for a package or a feature.
    parents: BTreeMap<Node, BTreeSet<Node>>,
    /// The packages of the project itself, where cargo starts.
    roots: BTreeSet<usize>,
    /// Which package depends on which other ones.
    direct: BTreeMap<usize, BTreeSet<usize>>,
    /// Packages for which the usual tree leaves open who asks for a feature.
    unclear: BTreeSet<usize>,
}

impl Graph {
    pub fn is_root(&self, package: usize) -> bool {
        self.roots.contains(&package)
    }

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
        graph.read_packages(&lines(packages)?);
        graph.read_features(&lines(features)?)?;
        let open = graph.unexplained();
        graph.unclear.extend(open);
        Ok(graph)
    }

    /// Packages with a feature that is on although nobody seems to ask for it.
    ///
    /// Cargo starts its tree at the packages of the project and not at the features that are on in them. So
    /// what the project's own feature table hands on is missing there.
    fn unexplained(&self) -> BTreeSet<usize> {
        let explained = |package: usize, feature: &String| self.parents.contains_key(&Node::Feature(package, feature.clone()));
        let inside = (0..self.packages.len()).filter(|package| !self.packages[*package].local && !self.packages[*package].outside);
        inside.filter(|package| self.packages[*package].features.iter().any(|feature| !explained(*package, feature))).collect()
    }

    fn package(&mut self, line: &Text<'_>, outside: bool) -> Option<usize> {
        let Text::Package { name, features, licence } = line else { return None };
        let package = self.index.get(*name).copied().unwrap_or_else(|| {
            let new = Package { outside, ..describe(name, licence) };
            // What was taken from Cargo.lock has no source yet.
            let locked = |package: &Package| package.outside && package.name == new.name && package.version == new.version;
            if let Some(package) = self.packages.iter().position(locked) {
                self.packages[package] = new;
                package
            } else {
                self.packages.push(new);
                self.packages.len() - 1
            }
        });
        self.index.insert((*name).to_owned(), package);
        // The same package can be built twice, for this computer and for the target. What is on in one is on.
        // What cargo says about other platforms does not change what is on here.
        if !outside || self.packages[package].outside {
            self.packages[package].features.extend(features.split(',').filter(|f| !f.is_empty()).map(str::to_owned));
        }
        Some(package)
    }

    fn read_packages(&mut self, lines: &[Line<'_>]) {
        let mut way = Vec::new();
        for line in lines {
            let Some(package) = self.package(&line.text, false) else { continue };
            way.truncate(line.depth);
            match way.last() {
                Some(parent) => self.direct.entry(*parent).or_default().insert(package),
                None => self.roots.insert(package),
            };
            way.push(package);
        }
    }

    fn read_features(&mut self, lines: &[Line<'_>]) -> Result<()> {
        let mut way: Vec<Node> = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            way.truncate(line.depth);
            let mut parent = way.last().cloned();
            let node = match &line.text {
                package @ Text::Package { .. } => self.package(package, false).map(Node::Package),
                Text::Feature { name, feature } => {
                    let package = if line.seen {
                        // Cargo spells out a feature once and then only repeats its name, without the version.
                        let fitting = self.seen_before(name, feature, parent.as_ref());
                        if fitting.len() > 1 {
                            // The line fits more than one version. The tree turned around knows which one it is.
                            self.unclear.extend(&fitting);
                            parent = None;
                        }
                        fitting.first().copied()
                    } else {
                        // A feature that is spelled out names its package on one of the next lines.
                        let below = lines[at + 1..].iter().take_while(|below| below.depth > line.depth);
                        let package = below.filter(|below| below.depth == line.depth + 1).find(|below| below.is_package(name));
                        package.and_then(|below| self.package(&below.text, false))
                    };
                    package.map(|package| Node::Feature(package, (*feature).to_owned()))
                }
            };
            let node = node.ok_or_else(|| unknown(line.whole))?;
            self.parents.entry(node.clone()).or_default().extend(parent);
            way.push(node);
        }
        Ok(())
    }

    /// The versions of a package that a repeated line can mean: those that the parent depends on.
    fn seen_before(&self, name: &str, feature: &str, parent: Option<&Node>) -> Vec<usize> {
        let known = |package: &usize| {
            self.packages[*package].name == name && self.parents.contains_key(&Node::Feature(*package, feature.to_owned()))
        };
        let near = |package: &usize| match parent {
            Some(Node::Feature(own, _)) if own == package => true,
            Some(parent) => self.direct.get(&parent.package()).is_some_and(|below| below.contains(package)),
            None => false,
        };
        let known: Vec<usize> = (0..self.packages.len()).filter(known).collect();
        let near: Vec<usize> = known.iter().copied().filter(near).collect();
        if near.is_empty() {
            known
        } else {
            near
        }
    }

    /// Reads a tree that is turned around: here everything hangs below what it asks for.
    fn read_around(&mut self, lines: &[Line<'_>], outside: bool) -> Result<()> {
        // Each step of the way holds more than one node only when several versions fit the same line.
        let mut way: Vec<Vec<Node>> = Vec::new();
        for line in lines {
            way.truncate(line.depth);
            let wanted = way.last().cloned().unwrap_or_default();
            let nodes: Vec<Node> = match &line.text {
                package @ Text::Package { .. } => self.package(package, outside).map(Node::Package).into_iter().collect(),
                Text::Feature { name, feature } => {
                    let of = |package: usize| Node::Feature(package, (*feature).to_owned());
                    self.who_can_ask(name, feature, &wanted).into_iter().map(of).collect()
                }
            };
            if nodes.is_empty() {
                return Err(unknown(line.whole));
            }
            for node in &nodes {
                self.parents.entry(node.clone()).or_default();
                for wanted in &wanted {
                    self.parents.entry(wanted.clone()).or_default().insert(node.clone());
                }
            }
            way.push(nodes);
        }
        Ok(())
    }

    /// The versions of a package whose feature can ask for one of these nodes.
    fn who_can_ask(&self, name: &str, feature: &str, wanted: &[Node]) -> Vec<usize> {
        let named: Vec<usize> = (0..self.packages.len()).filter(|package| self.packages[*package].name == name).collect();
        let wanted: BTreeSet<usize> = wanted.iter().map(Node::package).collect();
        let own: Vec<usize> = named.iter().copied().filter(|package| wanted.contains(package)).collect();
        if !own.is_empty() {
            return own;
        }
        let depends = |package: &usize| self.direct.get(package).is_some_and(|below| !below.is_disjoint(&wanted));
        let has_it = |package: &usize| self.packages[*package].features.contains(feature);
        let mut fitting = named;
        for fits in [&depends as &dyn Fn(&usize) -> bool, &has_it] {
            let better: Vec<usize> = fitting.iter().copied().filter(|package| fits(package)).collect();
            if !better.is_empty() {
                fitting = better;
            }
        }
        fitting
    }

    /// Packages that only stand in Cargo.lock. They may be the ones who ask, so their versions count too.
    fn add_locked(&mut self, lock: &str) {
        for (name, version) in manifest::locked(lock) {
            if !self.packages.iter().any(|package| package.name == name && package.version == version) {
                let (source, licence, features) = (None, String::new(), BTreeSet::new());
                self.packages.push(Package { name, version, source, licence, features, proc_macro: false, local: false, outside: true });
            }
        }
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
    // Newer versions of cargo write the source behind `(proc-macro)`, older ones before it.
    let (name_and_version, rest) = text.split_once(" (").unwrap_or((text, ""));
    let (rest, proc_macro) = if let Some(rest) = rest.strip_prefix("proc-macro)") {
        (rest.trim_start().trim_start_matches('('), true)
    } else if let Some(rest) = rest.strip_suffix(" (proc-macro)") {
        (rest, true)
    } else {
        (rest, false)
    };
    let source = rest.strip_suffix(')').map(str::to_owned);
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
        outside: false,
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
    let packages = tree(snapshot, &options.selection, kinds, &[])?;
    let features = tree(snapshot, &options.selection, &format!("features,{kinds}"), &[])?;
    let mut graph = Graph::from_text(&packages, &features)?;
    if !graph.unclear.is_empty() {
        let unclear = std::mem::take(&mut graph.unclear);
        let around = tree(snapshot, &options.selection, &format!("features,{kinds}"), &names(&graph, &unclear))?;
        graph.read_around(&lines(&around)?, false)?;
    }
    Ok(graph)
}

/// The old resolver switches on everywhere what only tests or other platforms want. When that is so on one of
/// the two sides, this looks there on both, so that the one who asks gets a name.
pub fn look_outside(sides: [(&mut Graph, &Snapshot); 2], options: &Options) {
    let open: BTreeSet<String> =
        sides.iter().flat_map(|(graph, _)| graph.unexplained().into_iter().map(|package| graph.packages[package].name.clone())).collect();
    if open.is_empty() {
        return;
    }
    let mut selection = Vec::new();
    let mut given = options.selection.iter();
    while let Some(option) = given.next() {
        if option == "--target" {
            given.next();
        } else {
            selection.push(option.clone());
        }
    }
    selection.extend(["--target".to_owned(), "all".to_owned()]);
    for (graph, snapshot) in sides {
        graph.add_locked(&snapshot.lock_text());
        let wanted = |package: &usize| !graph.packages[*package].outside && open.contains(&graph.packages[*package].name);
        let wanted = (0..graph.packages.len()).filter(wanted).collect();
        // Without the network, crates for other platforms may not be at hand. Then the question stays open,
        // and the result says so.
        let around = tree(snapshot, &selection, "features,normal,build,dev", &names(graph, &wanted));
        let _ = around.and_then(|around| graph.read_around(&lines(&around)?, true));
    }
}

fn names(graph: &Graph, packages: &BTreeSet<usize>) -> Vec<String> {
    packages.iter().map(|package| format!("--invert={}@{}", graph.packages[*package].name, graph.packages[*package].version)).collect()
}

fn tree(snapshot: &Snapshot, selection: &[String], edges: &str, around: &[String]) -> Result<String> {
    let mut command = snapshot.cargo("tree");
    command.args(["--prefix", "depth", "--color", "never", "--edges", edges]);
    command.args(["--format", &["{p}", "{f}", "{l}"].join(BETWEEN)]);
    ask(command.args(selection).args(around))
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
        let app = find(&graph, "app", "0.1.0");
        assert!(graph.packages[app].local && graph.is_root(app) && graph.unclear.is_empty());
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
    fn a_feature_that_nobody_asks_for_is_looked_up_the_other_way_round() {
        let packages = "0app v0.1.0 (/work/app) ;; default ;; MIT\n1pool v1.0.0 ;; std ;; MIT\n";
        let mut graph = Graph::from_text(packages, packages).unwrap();
        let (app, pool) = (find(&graph, "app", "0.1.0"), find(&graph, "pool", "1.0.0"));
        assert_eq!(graph.unclear, BTreeSet::from([pool]));
        let around = "0pool v1.0.0 ;; std ;; MIT\n1app v0.1.0 (/work/app) ;; default ;; MIT\n1pool feature \"std\"\n2app feature \"default\" (command-line)\n";
        graph.read_around(&lines(around).unwrap(), false).unwrap();
        let asks: Vec<&Node> = graph.parents(&Node::Feature(pool, "std".into())).collect();
        assert_eq!(asks, [&Node::Feature(app, "default".into())]);
        assert!(graph.unexplained().is_empty());
    }

    #[test]
    fn reads_every_kind_of_package() {
        let git = describe("lib v0.1.0 (https://host/lib?branch=main#1a2b3c4d)", "MIT");
        assert_eq!((git.name.as_str(), git.local, git.source.as_deref()), ("lib", false, Some("https://host/lib?branch=main#1a2b3c4d")));
        let derive = describe("some_derive v1.0.0 (proc-macro)", "MIT");
        assert!(derive.proc_macro && derive.source.is_none());
        for own in ["own_derive v1.0.0 (proc-macro) (/work/own (copy))", "own_derive v1.0.0 (/work/own (copy)) (proc-macro)"] {
            let own = describe(own, "");
            assert!(own.proc_macro && own.local && own.source.as_deref() == Some("/work/own (copy)"));
        }
        let other = describe("some_derive v1.0.0 (proc-macro) (registry `mine`)", "");
        assert!(other.proc_macro && !other.local);
    }

    #[test]
    fn a_line_that_is_not_understood_is_an_error() {
        assert!(Graph::from_text(PACKAGES, "0something else entirely\n").is_err());
        assert!(Graph::from_text(PACKAGES, "0lost feature \"x\"\n").is_err());
    }
}
