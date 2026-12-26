//! The way back: a command that takes away what crept in. It is tried on the copy before anybody reads it.

use std::{collections::HashSet, fs, process::Command};

use crate::{
    cargo::{complaint, run},
    cli::Options,
    compare::Comparison,
    problem::{Context, Result},
    snapshot::Snapshot,
    sources::Sources,
    story::{Group, Story, Update, WayBack, Who},
    tree::{self, Graph},
};

/// More groups than this would only make people wait.
const MOST_GROUPS: usize = 6;
/// So many crates may have to go back together.
const MOST_STEPS: usize = 6;

pub fn try_ways_back(story: &mut Story, before: &Graph, now: &Snapshot, sources: &Sources, options: &Options) -> Result<()> {
    let lock = now.lock();
    let saved = fs::read(&lock).context(|| "could not read the copy of Cargo.lock".into())?;
    let updated = story.updated.clone();
    for group in story.groups.iter_mut().filter(|group| matches!(group.who, Who::Updated(_))).take(MOST_GROUPS) {
        let Who::Updated(update) = &group.who else { continue };
        group.way_back = match find_way_back(now, update, &updated, &saved)? {
            Way::Found(commands) => {
                let after = tree::read(now, options)?;
                let left = names(&Comparison::new(before, &after, sources).tell().groups);
                let let_in = names(std::slice::from_ref(group));
                let takes_away = let_in.difference(&left).count();
                (takes_away > 0).then_some(WayBack::Tried { commands, takes_away, of: let_in.len() })
            }
            Way::Blocked { by, yours } => Some(WayBack::Blocked { by, yours }),
            Way::Unknown => None,
        };
        fs::write(&lock, &saved).context(|| "could not restore the copy of Cargo.lock".into())?;
    }
    Ok(())
}

enum Way {
    Found(Vec<String>),
    Blocked { by: String, yours: bool },
    Unknown,
}

/// Takes one crate back to its old version. When another updated crate needs the new version, that one goes
/// back first.
fn find_way_back(now: &Snapshot, update: &Update, updated: &[Update], lock: &[u8]) -> Result<Way> {
    let mut commands = Vec::new();
    let mut open = vec![update.clone()];
    for _ in 0..2 * MOST_STEPS {
        let Some(next) = open.last().cloned() else { return Ok(Way::Found(commands)) };
        let output = run(&mut go_back(now, &next))?;
        if output.status.success() {
            commands.push(format!("cargo update {} --precise {}", specific(&next, lock), next.from));
            open.pop();
            continue;
        }
        let complaint = complaint(&output);
        if complaint.contains("did not match any packages") {
            // It has gone back together with another one.
            open.pop();
            continue;
        }
        let Some((by, version, yours)) = who_needs_it(&complaint) else { return Ok(Way::Unknown) };
        match updated.iter().find(|update| update.name == by && update.to == version) {
            Some(first) if !yours && !open.contains(first) && open.len() < MOST_STEPS => open.push(first.clone()),
            _ => return Ok(Way::Blocked { by, yours }),
        }
    }
    Ok(Way::Unknown)
}

fn go_back(now: &Snapshot, update: &Update) -> Command {
    let mut command = now.cargo("update");
    // The old version was read before, so it is at hand. This is only a try and does not need the network.
    command.args((!now.offline()).then_some("--offline"));
    command.args(["--precise", &update.from, &format!("{}@{}", update.name, update.to)]);
    command
}

/// Reads "required by package `net-kit v0.3.2`" in what cargo says when a version is not possible.
fn who_needs_it(complaint: &str) -> Option<(String, String, bool)> {
    let (_, rest) = complaint.split_once("required by package `")?;
    let (package, _) = rest.split_once('`')?;
    let (name, version) = package.split_once(" v")?;
    let (version, folder) = version.split_once(" (").map_or((version, ""), |(version, folder)| (version, folder));
    Some((name.to_owned(), version.to_owned(), !folder.is_empty() && !folder.contains("://") && !folder.starts_with("registry ")))
}

/// The name of the crate, and its version when there are several of it.
fn specific(update: &Update, lock: &[u8]) -> String {
    if is_there_twice(lock, &update.name) {
        format!("{}@{}", update.name, update.to)
    } else {
        update.name.clone()
    }
}

fn is_there_twice(lock: &[u8], name: &str) -> bool {
    String::from_utf8_lossy(lock).lines().filter(|line| *line == format!("name = \"{name}\"")).count() > 1
}

fn names(groups: &[Group]) -> HashSet<String> {
    let mut names = HashSet::new();
    for group in groups {
        for on in &group.features {
            names.extend(on.asked.iter().chain(&on.through).map(|feature| format!("{}/{feature}", on.name)));
        }
        names.extend(group.crates.iter().map(|new| format!("{} {}", new.name, new.version)));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_who_needs_the_new_version() {
        let crates_io =
            "error: failed to select a version for the requirement `a = \"^2\"`\nrequired by package `net-kit v0.3.2`\n    ... which";
        assert_eq!(who_needs_it(crates_io), Some(("net-kit".into(), "0.3.2".into(), false)));
        assert_eq!(who_needs_it("required by package `app v0.1.0 (/work/app)`"), Some(("app".into(), "0.1.0".into(), true)));
        assert_eq!(who_needs_it("error: something else"), None);
    }
}
