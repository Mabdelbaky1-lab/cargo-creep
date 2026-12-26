//! Compares two builds and finds out who let the new things in.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use crate::{
    sources::{Opening, Sources},
    story::{Group, New, Off, On, Story, Update, Who},
    tree::{Graph, Node, Package},
};

pub struct Comparison<'a> {
    old: &'a Graph,
    new: &'a Graph,
    /// For each package of the new graph the one that stood in its place before.
    was: Vec<Option<usize>>,
    sources: &'a Sources,
}

/// Who let something in, by the number of the package in the new graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    Yours(usize),
    Updated(usize),
    Picked(usize),
    /// Somebody who is not part of this build, and whose name cargo did not tell.
    Outside,
}

impl Cause {
    fn package(self) -> Option<usize> {
        match self {
            Cause::Yours(package) | Cause::Updated(package) | Cause::Picked(package) => Some(package),
            Cause::Outside => None,
        }
    }
}

type Causes = BTreeMap<Cause, Vec<Node>>;

/// One new thing: a feature of a crate that was there before, or a whole crate.
struct Thing {
    node: Node,
    causes: Causes,
}

impl<'a> Comparison<'a> {
    pub fn new(old: &'a Graph, new: &'a Graph, sources: &'a Sources) -> Self {
        Self { was: pair(&old.packages, &new.packages), old, new, sources }
    }

    /// Tells what is new and who let it in.
    pub fn tell(&self) -> Story {
        let things = self.things();
        Story {
            groups: self.groups(&things),
            switched_off: self.switched_off(),
            gone: self.gone(),
            updated: self.updated(),
            twice: self.twice(),
            new_build_scripts: self.new_build_scripts(),
            ..Story::default()
        }
    }

    fn package(&self, index: usize) -> &Package {
        &self.new.packages[index]
    }

    fn is_new(&self, node: &Node) -> bool {
        let Some(old) = self.was[node.package()] else { return true };
        match node {
            // It can have been in Cargo.lock for the tests, and be new in the program.
            Node::Package(package) => self.old.packages[old].outside && !self.package(*package).outside,
            Node::Feature(_, feature) => !self.old.has(&Node::Feature(old, feature.clone())),
        }
    }

    /// Packages that take part in both builds, before and now.
    fn both(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let pairs = self.was.iter().enumerate().filter_map(|(new, old)| Some(((*old)?, new)));
        pairs.filter(|(old, new)| !self.old.packages[*old].outside && !self.package(*new).outside)
    }

    /// The version before, when it was another one.
    fn update(&self, package: usize) -> Option<Update> {
        let (old, new) = (&self.old.packages[self.was[package]?], self.package(package));
        // The source of a package that only stands in Cargo.lock is not known here.
        let moved = !new.local && !old.outside && !new.outside && old.source != new.source;
        (old.version != new.version || moved).then(|| Update { name: new.name.clone(), from: label(old), to: label(new) })
    }

    fn switched_on(&self, package: usize) -> impl Iterator<Item = Node> + '_ {
        let features = (!self.is_new(&Node::Package(package))).then_some(&self.package(package).features);
        features.into_iter().flatten().map(move |f| Node::Feature(package, f.clone())).filter(|node| self.is_new(node))
    }

    /// The features that have to be blamed for an optional dependency: whoever switched them on let it in, even
    /// when the package that has them came in a new version too. Empty when the dependency is there anyway.
    fn opened_by(&self, package: usize, dependency: usize) -> Vec<Node> {
        if package == dependency {
            return Vec::new();
        }
        let opening = self.sources.opening(self.package(package), &self.package(dependency).name);
        let on: Vec<Node> = match opening {
            Opening::Always => return Vec::new(),
            Opening::By(features) => {
                features.into_iter().map(|name| Node::Feature(package, name)).filter(|node| self.new.has(node)).collect()
            }
            // Without the manifest it can be any feature that is new, as long as nothing else has changed there.
            Opening::Unknown if self.package(package).local || self.update(package).is_some() => return Vec::new(),
            Opening::Unknown => self.switched_on(package).collect(),
        };
        if on.iter().all(|node| self.is_new(node)) {
            on
        } else {
            Vec::new()
        }
    }

    fn things(&self) -> Vec<Thing> {
        (0..self.new.packages.len())
            .filter(|package| !self.package(*package).outside)
            .flat_map(
                |package| {
                    if self.is_new(&Node::Package(package)) {
                        vec![Node::Package(package)]
                    } else {
                        self.switched_on(package).collect()
                    }
                },
            )
            .map(|node| Thing { causes: self.causes(&node), node })
            .collect()
    }

    /// Walks up from a new thing to everything that was there before and now asks for it. Each step leads
    /// over something that is new itself, so the last step is where it began.
    fn causes(&self, thing: &Node) -> Causes {
        let mut causes = Causes::new();
        let mut below = BTreeMap::<Node, Node>::new();
        let mut seen = HashSet::from([thing.clone()]);
        let mut open = VecDeque::from([thing.clone()]);
        while let Some(node) = open.pop_front() {
            let mut follow = |next: Node, open: &mut VecDeque<Node>| {
                if seen.insert(next.clone()) {
                    below.insert(next.clone(), node.clone());
                    open.push_back(next);
                }
            };
            let mut ends = Vec::new();
            let package = node.package();
            let parents: Vec<&Node> = if matches!(node, Node::Package(_)) && self.new.is_root(package) {
                // A new package of the project itself. Who else uses it does not matter.
                ends.push((Cause::Yours(package), vec![node.clone()]));
                Vec::new()
            } else {
                self.new.parents(&node).collect()
            };
            if ends.is_empty() && parents.is_empty() {
                // Nobody else asks for it: a feature of the project itself, or cargo did not tell who it is.
                let cause = if self.package(package).local { Cause::Yours(package) } else { Cause::Outside };
                ends.push((cause, vec![node.clone()]));
            }
            for parent in parents {
                if self.is_new(parent) {
                    follow(parent.clone(), &mut open);
                    continue;
                }
                let above = parent.package();
                let opened = self.opened_by(above, package);
                if !opened.is_empty() {
                    for feature in opened {
                        follow(feature, &mut open);
                    }
                } else if self.package(above).local {
                    ends.push((Cause::Yours(above), vec![parent.clone()]));
                } else if self.update(above).is_some() {
                    ends.extend(self.who_moved(above).into_iter().map(|(cause, mut way)| {
                        way.push(parent.clone());
                        (cause, way)
                    }));
                } else {
                    // The same crate as before now uses another version of something.
                    ends.push((Cause::Picked(above), vec![parent.clone()]));
                }
            }
            for (cause, mut way) in ends {
                causes.entry(cause).or_insert_with(|| {
                    let mut step = Some(&node);
                    while let Some(node) = step {
                        if way.last() != Some(node) {
                            way.push(node.clone());
                        }
                        step = below.get(node);
                    }
                    way
                });
            }
        }
        causes
    }

    /// Who is behind the new version of a package. A compatible version can come by itself. A big step only
    /// happens when those who use the package ask for it, so then the cause is further up. Gives the way
    /// down from each cause.
    fn who_moved(&self, package: usize) -> Vec<(Cause, Vec<Node>)> {
        let mut found = Vec::new();
        let mut seen = HashSet::from([package]);
        let mut open = VecDeque::from([vec![package]]);
        while let Some(way) = open.pop_front() {
            let at = way[0];
            let above = self.packages_above(at);
            let stands = |above: &usize| self.package(*above).local || (self.was[*above].is_some() && self.update(*above).is_none());
            let cause = match self.was[at] {
                _ if self.package(at).local => Some(Cause::Yours(at)),
                None => None,
                Some(_) if self.update(at).is_none() => Some(Cause::Picked(at)),
                Some(old) if compatible(&self.old.packages[old].version) == compatible(&self.package(at).version) => {
                    Some(Cause::Updated(at))
                }
                Some(_) => (above.is_empty() || above.iter().any(stands)).then_some(Cause::Updated(at)),
            };
            match cause {
                Some(cause) => found.push((cause, way.into_iter().map(Node::Package).collect())),
                None => open.extend(above.into_iter().filter(|above| seen.insert(*above)).map(|above| [&[above], way.as_slice()].concat())),
            }
        }
        if found.is_empty() {
            found.push((Cause::Updated(package), vec![Node::Package(package)]));
        }
        found
    }

    /// Every thing goes to one cause: to the project itself when it asked for it, and otherwise to the crate
    /// that explains the most, so that there are as few groups as possible.
    fn groups(&self, things: &[Thing]) -> Vec<Group> {
        let mut weight = BTreeMap::<Cause, usize>::new();
        for cause in things.iter().flat_map(|thing| thing.causes.keys()) {
            *weight.entry(*cause).or_default() += 1;
        }
        let rank = |cause: &Cause| (matches!(cause, Cause::Yours(_)), weight.get(cause).copied().unwrap_or(0));
        let mut sorted = BTreeMap::<Cause, Vec<&Thing>>::new();
        for thing in things {
            if let Some(cause) = thing.causes.keys().max_by_key(|cause| (rank(cause), std::cmp::Reverse(**cause))) {
                sorted.entry(*cause).or_default().push(thing);
            }
        }
        let licences: BTreeSet<&str> = self.old.packages.iter().flat_map(|package| alternatives(&package.licence)).collect();
        let mut groups: Vec<_> = sorted
            .into_iter()
            .map(|(cause, things)| {
                let mut group = Group {
                    who: self.who(cause),
                    way: cause.package().map(|package| self.names(&self.way_to(package))).unwrap_or_default(),
                    features: self.features(cause, &things),
                    crates: Vec::new(),
                    way_back: None,
                };
                for thing in things.iter().filter(|thing| matches!(thing.node, Node::Package(_))) {
                    let package = self.package(thing.node.package());
                    group.crates.push(New {
                        name: package.name.clone(),
                        version: label(package),
                        licence: package.licence.clone(),
                        first_of_licence: !alternatives(&package.licence).any(|licence| licences.contains(licence)),
                        proc_macro: package.proc_macro,
                        build_script: self.sources.has_build_script(package),
                        also: self.others(cause, &thing.causes),
                        way: self.names(&thing.causes[&cause]),
                    });
                }
                group.crates.sort_by_key(|new| new.way.len());
                group
            })
            .collect();
        // First what nobody asked for, and there the biggest group.
        groups.sort_by_key(|group| {
            (matches!(group.who, Who::Yours(_)), std::cmp::Reverse(group.count_features()), std::cmp::Reverse(group.crates.len()))
        });
        groups
    }

    fn features(&self, cause: Cause, things: &[&Thing]) -> Vec<On> {
        let mut by_package = BTreeMap::<usize, Vec<&Thing>>::new();
        for thing in things.iter().filter(|thing| matches!(thing.node, Node::Feature(..))) {
            by_package.entry(thing.node.package()).or_default().push(thing);
        }
        let mut found: Vec<On> = by_package
            .into_iter()
            .map(|(package, things)| {
                // A feature comes along when only new features of the same crate ask for it.
                let comes_along = |thing: &&&Thing| {
                    let own = |parent: &Node| matches!(parent, Node::Feature(own, _) if *own == package) && self.is_new(parent);
                    let mut parents = self.new.parents(&thing.node).peekable();
                    parents.peek().is_some() && parents.all(own)
                };
                let name = |thing: &&Thing| match &thing.node {
                    Node::Feature(_, feature) => feature.clone(),
                    Node::Package(_) => String::new(),
                };
                let first = things.iter().find(|thing| !comes_along(thing)).unwrap_or(&things[0]);
                On {
                    name: self.package(package).name.clone(),
                    version: label(self.package(package)),
                    asked: things.iter().filter(|thing| !comes_along(thing)).map(name).collect(),
                    through: things.iter().filter(comes_along).map(name).collect(),
                    also: self.others(cause, &first.causes),
                    way: self.names(&first.causes[&cause]),
                }
            })
            .collect();
        found.sort_by_key(|on| std::cmp::Reverse(on.asked.len() + on.through.len()));
        found
    }

    fn others(&self, cause: Cause, causes: &Causes) -> Vec<Who> {
        causes.keys().filter(|other| **other != cause).map(|other| self.who(*other)).collect()
    }

    fn who(&self, cause: Cause) -> Who {
        let Some(package) = cause.package() else { return Who::Outside };
        let (name, version) = (self.package(package).name.clone(), label(self.package(package)));
        match (cause, self.update(package)) {
            (Cause::Updated(_), Some(update)) => Who::Updated(update),
            (Cause::Yours(_), _) => Who::Yours(name),
            _ => Who::Picked { name, version },
        }
    }

    /// The shortest way from a package of the project to this one.
    fn way_to(&self, package: usize) -> Vec<Node> {
        let mut below = BTreeMap::<usize, usize>::new();
        let mut open = VecDeque::from([package]);
        let mut seen = HashSet::from([package]);
        while let Some(at) = open.pop_front() {
            if self.package(at).local {
                let mut way = vec![Node::Package(at)];
                let mut step = at;
                while let Some(next) = below.get(&step) {
                    way.push(Node::Package(*next));
                    step = *next;
                }
                return way;
            }
            for above in self.packages_above(at) {
                if seen.insert(above) {
                    below.insert(above, at);
                    open.push_back(above);
                }
            }
        }
        vec![Node::Package(package)]
    }

    fn packages_above(&self, package: usize) -> BTreeSet<usize> {
        let features = self.package(package).features.iter().map(|feature| Node::Feature(package, feature.clone()));
        let default = Node::Feature(package, "default".to_owned());
        features
            .chain([Node::Package(package), default])
            .flat_map(|node| self.new.parents(&node).map(Node::package).collect::<Vec<_>>())
            .filter(|above| *above != package)
            .collect()
    }

    fn names(&self, way: &[Node]) -> Vec<String> {
        let mut names: Vec<String> = way
            .iter()
            .map(|node| match node {
                Node::Package(package) => format!("{} {}", self.package(*package).name, label(self.package(*package))),
                Node::Feature(package, feature) => format!("{}/{feature}", self.package(*package).name),
            })
            .collect();
        names.dedup();
        names
    }

    fn switched_off(&self) -> Vec<Off> {
        self.both()
            .filter_map(|(old, new)| {
                let package = self.package(new);
                let features: Vec<String> = self.old.packages[old].features.difference(&package.features).cloned().collect();
                (!features.is_empty()).then(|| Off { name: package.name.clone(), version: label(package), features })
            })
            .collect()
    }

    fn gone(&self) -> Vec<(String, String)> {
        let kept: HashSet<usize> = self.both().map(|(old, _)| old).collect();
        let gone = self.old.packages.iter().enumerate().filter(|(old, package)| !package.outside && !kept.contains(old));
        gone.map(|(_, package)| (package.name.clone(), label(package))).collect()
    }

    /// Crates in another version. What belongs to the project itself does not count.
    fn updated_crates(&self) -> impl Iterator<Item = (usize, usize, Update)> + '_ {
        self.both().filter_map(|(old, new)| Some((old, new, self.update(new)?))).filter(|(_, new, _)| !self.package(*new).local)
    }

    fn updated(&self) -> Vec<Update> {
        let mut updated: Vec<Update> = self.updated_crates().map(|(_, _, update)| update).collect();
        updated.sort_by(|a, b| a.name.cmp(&b.name));
        updated
    }

    fn new_build_scripts(&self) -> Vec<(String, String)> {
        let runs = |package: &Package, expected| self.sources.has_build_script(package) == Some(expected);
        self.updated_crates()
            .filter(|(old, new, _)| runs(&self.old.packages[*old], false) && runs(self.package(*new), true))
            .map(|(_, new, _)| (self.package(new).name.clone(), label(self.package(new))))
            .collect()
    }

    fn twice(&self) -> Vec<(String, Vec<String>)> {
        let count = |packages: &[Package]| {
            let mut versions = BTreeMap::<String, BTreeSet<String>>::new();
            for package in packages.iter().filter(|package| !package.local && !package.outside) {
                versions.entry(package.name.clone()).or_default().insert(label(package));
            }
            versions
        };
        let before = count(&self.old.packages);
        count(&self.new.packages)
            .into_iter()
            .filter(|(name, versions)| versions.len() > 1 && versions.len() > before.get(name).map_or(0, BTreeSet::len))
            .map(|(name, versions)| (name, versions.into_iter().collect()))
            .collect()
    }
}

/// Finds for every package the one that stood in its place before: the same version if there is one, then a
/// compatible one, and then any other when there was only one before and there is only one now.
fn pair(old: &[Package], new: &[Package]) -> Vec<Option<usize>> {
    let mut was = vec![None; new.len()];
    let mut taken = HashSet::new();
    let mut round = |fits: &dyn Fn(&Package, &Package) -> bool| {
        for (index, package) in new.iter().enumerate().filter(|(index, _)| was[*index].is_none()).collect::<Vec<_>>() {
            let found = (0..old.len()).find(|at| old[*at].name == package.name && !taken.contains(at) && fits(&old[*at], package));
            if let Some(found) = found {
                taken.insert(found);
                was[index] = Some(found);
            }
        }
    };
    let count = |packages: &[Package], name: &str| packages.iter().filter(|package| package.name == name).count();
    round(&|a, b| a.version == b.version && (a.source == b.source || a.local && b.local));
    round(&|a, b| a.version == b.version || a.local && b.local);
    round(&|a, b| compatible(&a.version) == compatible(&b.version));
    round(&|a, b| count(old, &a.name) == 1 && count(new, &b.name) == 1);
    was
}

/// The part of a version that stays the same as long as an update is meant to be harmless.
fn compatible(version: &str) -> Vec<&str> {
    let front = version.split(['-', '+']).next().unwrap_or(version);
    let mut kept = Vec::new();
    for number in front.split('.') {
        kept.push(number);
        if number != "0" {
            break;
        }
    }
    kept
}

/// The version, and for a package from git also the commit.
fn label(package: &Package) -> String {
    match package.source.as_deref().and_then(|source| source.rsplit_once('#')) {
        Some((_, commit)) if !package.local => format!("{} ({})", package.version, &commit[..commit.len().min(8)]),
        _ => package.version.clone(),
    }
}

/// `MIT OR Apache-2.0` and the older `MIT/Apache-2.0` leave the choice.
fn alternatives(licence: &str) -> impl Iterator<Item = &str> {
    licence.split(" OR ").flat_map(|part| part.split('/')).map(|part| part.trim_matches(|c| "() ".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packages(list: &[(&str, &str)]) -> Vec<Package> {
        list.iter()
            .map(|(name, version)| Package {
                name: (*name).into(),
                version: (*version).into(),
                source: None,
                licence: "MIT".into(),
                features: BTreeSet::new(),
                proc_macro: false,
                local: false,
                outside: false,
            })
            .collect()
    }

    #[test]
    fn pairs_the_same_version_first_and_then_a_compatible_one() {
        let old = packages(&[("a", "0.1.4"), ("a", "0.2.0"), ("b", "1.0.0")]);
        let new = packages(&[("a", "0.2.0"), ("a", "0.1.9"), ("b", "1.4.2")]);
        assert_eq!(pair(&old, &new), [Some(1), Some(0), Some(2)]);
    }

    #[test]
    fn a_second_copy_is_new_and_a_big_step_is_an_update() {
        assert_eq!(pair(&packages(&[("a", "1.0.0")]), &packages(&[("a", "1.0.0"), ("a", "2.0.0")])), [Some(0), None]);
        assert_eq!(pair(&packages(&[("a", "1.0.0")]), &packages(&[("a", "2.0.0")])), [Some(0)]);
    }

    #[test]
    fn knows_which_updates_are_meant_to_be_harmless() {
        assert_eq!(compatible("1.2.3"), compatible("1.9.0"));
        assert_ne!(compatible("0.1.4"), compatible("0.2.0"));
        assert_ne!(compatible("0.0.1"), compatible("0.0.2"));
        assert_eq!(compatible("2.0.0-rc.1"), compatible("2.0.0"));
    }

    #[test]
    fn a_choice_of_licences_is_not_new_when_one_of_them_is_known() {
        assert_eq!(alternatives("MIT OR Apache-2.0").collect::<Vec<_>>(), ["MIT", "Apache-2.0"]);
        assert_eq!(alternatives("MIT/Apache-2.0").collect::<Vec<_>>(), ["MIT", "Apache-2.0"]);
        assert_eq!(alternatives("(MIT OR Apache-2.0) AND Unicode-3.0").count(), 2);
    }
}
