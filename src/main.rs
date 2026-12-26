//! `cargo creep` shows which features crept into a build after an update, and which crate let them in.

mod advice;
mod cargo;
mod cli;
mod compare;
mod manifest;
mod problem;
mod report;
mod snapshot;
mod sources;
mod story;
mod tree;

use std::{
    env, fs,
    io::{self, IsTerminal},
    process::ExitCode,
};

use cli::{Color, Deny, Format, Options, Wish};
use compare::Comparison;
use problem::{Context, Problem, Result};
use report::terminal::Paint;
use snapshot::{Project, Snapshot};
use sources::Sources;
use story::Story;

fn main() -> ExitCode {
    let wish = cli::read(env::args().skip(1));
    let result = wish.and_then(|wish| match wish {
        Wish::Help => {
            print!("{}", cli::HELP);
            Ok(ExitCode::SUCCESS)
        }
        Wish::Version => {
            println!("cargo-creep {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        Wish::Compare(options) => compare(&options),
    });
    result.unwrap_or_else(|problem| {
        working_on("");
        eprintln!("error: {problem}");
        ExitCode::from(2)
    })
}

fn compare(options: &Options) -> Result<ExitCode> {
    let project = Project::find(options.manifest.as_deref())?;
    let sides = Sides::choose(&project, options)?;
    let locks = [lock_file(&sides.old), lock_file(&sides.new)];
    let read = |snapshot, name: &str| {
        working_on(name);
        tree::read(snapshot, options).context(|| format!("while looking at {name}"))
    };
    let before = read(&sides.old, &sides.from)?;
    let after = read(&sides.new, &sides.to)?;

    let sources = Sources::of(&[&sides.old, &sides.new]);
    let mut story = Comparison::new(&before, &after, &sources).tell();
    story.elsewhere = elsewhere(&sides, &[&before, &after]);
    story.notes = sides.notes(&locks);
    story.from = sides.from;
    story.to = sides.to;
    working_on("the way back");
    advice::try_ways_back(&mut story, &before, &sides.new, &sources, options)?;
    working_on("");

    print!(
        "{}",
        match options.format {
            Format::Terminal => report::terminal::print(&story, Paint(colorful(options.color)), options.paths),
            Format::Markdown => report::markdown::print(&story),
            Format::Json => report::json::print(&story),
        }
    );
    Ok(if options.deny.iter().any(|what| crept_in(&story, *what)) { ExitCode::from(1) } else { ExitCode::SUCCESS })
}

/// The two states of the project that are compared.
struct Sides {
    old: Snapshot,
    new: Snapshot,
    from: String,
    to: String,
}

impl Sides {
    fn choose(project: &Project, options: &Options) -> Result<Self> {
        if let Some(what) = &options.preview {
            let (old, new) = (Snapshot::of_today(project)?, Snapshot::of_today(project)?);
            if lock_file(&old).is_empty() {
                return Err(Problem::new("there is no Cargo.lock yet, so there is nothing that an update could change"));
            }
            working_on("what `cargo update` does");
            let mut update = cargo::cargo(new.folder());
            update.arg("update").args(what).args(options.offline.then_some("--offline")).arg("--manifest-path").arg(new.manifest());
            cargo::ask(&mut update)?;
            let command = ["cargo update".to_owned()].iter().chain(what).cloned().collect::<Vec<_>>().join(" ");
            return Ok(Self { old, new, from: "your files as they are".into(), to: format!("your files after `{command}`") });
        }
        let named = |name: &str, commit: &str| {
            let short = &commit[..commit.len().min(7)];
            if commit.starts_with(name) {
                short.to_owned()
            } else {
                format!("{name} ({short})")
            }
        };
        let from = options.from.as_deref().unwrap_or("HEAD");
        let commit = project.commit(from)?;
        let old = Snapshot::of_commit(project, &commit)?;
        let (new, to) = match &options.to {
            Some(to) => {
                let commit = project.commit(to)?;
                (Snapshot::of_commit(project, &commit)?, named(to, &commit))
            }
            None => (Snapshot::of_today(project)?, "your files".to_owned()),
        };
        Ok(Self { old, new, from: named(from, &commit), to })
    }

    /// What somebody has to know to judge the result. `locks` are the lock files before cargo read them.
    fn notes(&self, locks: &[String; 2]) -> Vec<String> {
        let folders = self.old.as_today.iter().filter(|_| self.from != "your files as they are");
        let mut notes: Vec<String> =
            folders.map(|folder| format!("{} is not part of the commit, so both sides use it as it is today", folder.display())).collect();
        for (snapshot, before, name) in [(&self.old, &locks[0], &self.from), (&self.new, &locks[1], &self.to)] {
            if !before.is_empty() && lock_file(snapshot) != *before {
                notes.push(format!("Cargo.lock did not fit Cargo.toml in {name}, so cargo completed it, here in the copy"));
            }
        }
        notes
    }
}

fn lock_file(snapshot: &Snapshot) -> String {
    fs::read_to_string(snapshot.lock()).unwrap_or_default()
}

/// Packages that changed in Cargo.lock without taking part in this build.
fn elsewhere(sides: &Sides, graphs: &[&tree::Graph]) -> Vec<String> {
    let (old, new) = (manifest::locked(&lock_file(&sides.old)), manifest::locked(&lock_file(&sides.new)));
    let used = |name: &str, version: &str| {
        graphs.iter().flat_map(|graph| &graph.packages).any(|package| package.name == name && package.version == version)
    };
    new.difference(&old).filter(|(name, version)| !used(name, version)).map(|(name, version)| format!("{name} {version}")).collect()
}

fn crept_in(story: &Story, what: Deny) -> bool {
    match what {
        Deny::Features => story.crept_in().any(|group| !group.features.is_empty()),
        Deny::Crates => story.crept_in().any(|group| !group.crates.is_empty()),
        Deny::BuildScripts => {
            let new = story.crept_in().flat_map(|group| &group.crates).any(|new| new.build_script == Some(true) || new.proc_macro);
            new || !story.new_build_scripts.is_empty()
        }
    }
}

/// One line that stands for what is being done and goes away again. The first look at a project can take a
/// moment, when cargo has to download old versions.
fn working_on(what: &str) {
    if io::stderr().is_terminal() {
        eprint!("\r\x1b[2K{}", if what.is_empty() { String::new() } else { format!("  looking at {what} …") });
    }
}

fn colorful(color: Color) -> bool {
    match color {
        Color::Always => true,
        Color::Never => false,
        Color::Auto => io::stdout().is_terminal() && env::var_os("NO_COLOR").map_or(true, |value| value.is_empty()),
    }
}
