//! Three ways of telling the same story.

pub mod json;
pub mod markdown;
pub mod terminal;

use std::collections::BTreeMap;

use crate::story::{New, Story, WayBack, Who};

fn count(number: usize, one: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {one}s")
    }
}

/// `a, b and c`
fn list<S: AsRef<str>>(words: &[S]) -> String {
    match words {
        [] => String::new(),
        [one] => one.as_ref().to_owned(),
        [front @ .., last] => {
            let front: Vec<&str> = front.iter().map(AsRef::as_ref).collect();
            format!("{} and {}", front.join(", "), last.as_ref())
        }
    }
}

/// The first few words, and how many more there are.
fn shortened(words: &[String], most: usize) -> String {
    if words.len() <= most + 1 {
        list(words)
    } else {
        format!("{} and {} more", words[..most].join(", "), words.len() - most)
    }
}

fn headline(story: &Story) -> String {
    let features: usize = story.crept_in().map(super::story::Group::count_features).sum();
    let crates: usize = story.crept_in().map(|group| group.crates.len()).sum();
    let mut parts = Vec::new();
    if features > 0 {
        parts.push(count(features, "feature"));
    }
    if crates > 0 {
        parts.push(count(crates, "new crate"));
    }
    if parts.is_empty() {
        "Nothing crept in".to_owned()
    } else {
        format!("{} crept in", list(&parts))
    }
}

fn updates(story: &Story) -> String {
    match story.updated.len() {
        0 if story.is_quiet() => "The build uses the same crates and features as before".to_owned(),
        0 => "No crate was updated".to_owned(),
        1 => "1 crate was updated".to_owned(),
        number => format!("{number} crates were updated"),
    }
}

fn who(who: &Who) -> String {
    match who {
        Who::Updated(update) => format!("{} {}", update.name, update.to),
        Who::Yours(name) => format!("your own {name}"),
        Who::Picked { name, version } => format!("{name} {version}"),
        Who::Outside => "something outside this build".to_owned(),
    }
}

/// What a new crate does while the project is built.
fn remarks(new: &New) -> Vec<&'static str> {
    let mut remarks = Vec::new();
    if new.build_script == Some(true) {
        remarks.push("runs a build script");
    }
    if new.proc_macro {
        remarks.push("runs inside the compiler (proc macro)");
    }
    remarks
}

/// Licences that no crate in the build had before, each with the crates that brought it.
fn new_licences(story: &Story) -> Vec<String> {
    let mut found = BTreeMap::<&str, Vec<String>>::new();
    for new in story.groups.iter().flat_map(|group| &group.crates).filter(|new| new.first_of_licence) {
        found.entry(&new.licence).or_default().push(format!("{} {}", new.name, new.version));
    }
    found
        .into_iter()
        .map(|(licence, crates)| match licence {
            "" => format!("no licence named by {}", shortened(&crates, 2)),
            _ => format!("{licence}, with {}", shortened(&crates, 2)),
        })
        .collect()
}

/// What the tried command does, or who stands in its way.
fn effect(way_back: &WayBack) -> String {
    match way_back {
        WayBack::Tried { takes_away, of, .. } if takes_away == of => "tried on a copy: takes all of it away".to_owned(),
        WayBack::Tried { takes_away, of, .. } => format!("tried on a copy: takes {takes_away} of {of} away"),
        WayBack::Blocked { by, yours: true } => format!("only over Cargo.toml, because your own {by} asks for the new version"),
        WayBack::Blocked { by, yours: false } => format!("not with cargo update alone, because {by} asks for the new version"),
    }
}

fn also(others: &[Who]) -> Option<String> {
    (!others.is_empty()).then(|| {
        let names: Vec<String> = others.iter().map(who).collect();
        format!("also wanted by {}", shortened(&names, 3))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_lists_read_like_a_sentence() {
        assert_eq!((count(1, "feature"), count(2, "feature")), ("1 feature".into(), "2 features".into()));
        assert_eq!(list(&["a", "b", "c"]), "a, b and c");
        let words: Vec<String> = ["a", "b", "c", "d", "e"].map(str::to_owned).to_vec();
        assert_eq!(shortened(&words, 3), "a, b, c and 2 more");
        assert_eq!(shortened(&words[..4], 3), "a, b, c and d");
    }
}
