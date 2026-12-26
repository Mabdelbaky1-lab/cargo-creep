//! The way back: a command that takes away what crept in. It is tried on the copy before anybody reads it.

use std::{collections::HashSet, fs};

use crate::{
    cargo::{cargo, run},
    cli::Options,
    compare::Comparison,
    problem::{Context, Result},
    snapshot::Snapshot,
    sources::Sources,
    story::{Group, Story, WayBack, Who},
    tree::{self, Graph},
};

/// More groups than this would only make people wait.
const MOST: usize = 6;

pub fn try_ways_back(story: &mut Story, before: &Graph, now: &Snapshot, sources: &Sources, options: &Options) -> Result<()> {
    let lock = now.lock();
    let saved = fs::read(&lock).context(|| "could not read the copy of Cargo.lock".into())?;
    let several: HashSet<String> =
        story.updated.iter().map(|update| update.name.clone()).filter(|name| is_there_twice(&saved, name)).collect();
    for group in story.groups.iter_mut().take(MOST) {
        let Who::Updated(update) = &group.who else { continue };
        let mut command = cargo(now.folder());
        command.args(["update", "--offline", "--precise", &update.from, &format!("{}@{}", update.name, update.to)]);
        command.arg("--manifest-path").arg(now.manifest());
        let went_back = run(&mut command)?.status.success();
        let after = if went_back { tree::read(now, options).ok() } else { None };
        fs::write(&lock, &saved).context(|| "could not restore the copy of Cargo.lock".into())?;
        let Some(after) = after else { continue };

        let left = names(&Comparison::new(before, &after, sources).tell().groups);
        let let_in = names(std::slice::from_ref(group));
        let takes_away = let_in.difference(&left).count();
        if takes_away > 0 {
            let which = if several.contains(&update.name) { format!("{}@{}", update.name, update.to) } else { update.name.clone() };
            let command = format!("cargo update {which} --precise {}", update.from);
            group.way_back = Some(WayBack { command, takes_away, of: let_in.len() });
        }
    }
    Ok(())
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
