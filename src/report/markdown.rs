//! For a pull request.

use std::fmt::Write;

use super::{also, effect, headline, list, new_licences, remarks, shortened, updates};
use crate::story::{Group, New, Story, WayBack, Who};

pub fn print(story: &Story) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "### {}\n", headline(story));
    let _ = writeln!(out, "{}. Compared: {} against {}.\n", updates(story), story.to, story.from);
    if !story.groups.is_empty() {
        let _ = writeln!(out, "| Who let it in | What is new | Good to know |\n| --- | --- | --- |");
        for group in &story.groups {
            print_group(&mut out, group);
        }
        out.push('\n');
    }

    for (name, version) in &story.new_build_scripts {
        let _ = writeln!(out, "- **{name}** {version} now runs a build script and did not before");
    }
    for (name, versions) in &story.twice {
        let _ = writeln!(out, "- **{name}** is in the build more than once now: {}", list(versions));
    }
    for licence in new_licences(story) {
        let _ = writeln!(out, "- New licence in the build: {licence}");
    }
    for off in &story.switched_off {
        let _ = writeln!(out, "- Switched off in **{}** {}: {}", off.name, off.version, code(&off.features));
    }
    if !story.gone.is_empty() {
        let gone: Vec<String> = story.gone.iter().map(|(name, version)| format!("{name} {version}")).collect();
        let _ = writeln!(out, "- Gone: {}", list(&gone));
    }
    if !story.elsewhere.is_empty() {
        let _ = writeln!(out, "- Changed in Cargo.lock, but not used by this build: {}", shortened(&story.elsewhere, 6));
    }
    for note in &story.notes {
        let _ = writeln!(out, "- Note: {note}");
    }
    if !story.updated.is_empty() {
        let _ = writeln!(out, "\n<details><summary>All updated crates</summary>\n");
        for update in &story.updated {
            let _ = writeln!(out, "- {} {} → {}", update.name, update.from, update.to);
        }
        let _ = writeln!(out, "\n</details>");
    }
    out
}

fn print_group(out: &mut String, group: &Group) {
    let mut who = match &group.who {
        Who::Updated(update) => format!("**{}** {} → {}", update.name, update.from, update.to),
        Who::Yours(name) => format!("your own **{name}**"),
        Who::Picked { name, version } => format!("**{name}** {version}, unchanged"),
        Who::Outside => "something outside this build: tests or other platforms, with resolver 1".to_owned(),
    };
    for on in &group.features {
        let mut what = format!("`{}` {}: {}", on.name, on.version, code(&on.asked));
        if !on.through.is_empty() {
            let _ = write!(what, "<br>and through that {}", code(&on.through));
        }
        let _ = writeln!(out, "| {who} | {what} | {} |", also(&on.also).unwrap_or_default());
        who.clear();
    }
    let (loud, quiet): (Vec<&New>, Vec<&New>) = group.crates.iter().partition(|new| !remarks(new).is_empty());
    let share = quiet.len() > 4;
    for new in loud.iter().chain(quiet.iter().filter(|_| !share)) {
        let good_to_know: Vec<String> = remarks(new).into_iter().map(str::to_owned).chain(also(&new.also)).collect();
        let _ = writeln!(out, "| {who} | new crate `{}` {} | {} |", new.name, new.version, good_to_know.join(", "));
        who.clear();
    }
    if share {
        let names: Vec<String> = quiet.iter().map(|new| format!("`{}` {}", new.name, new.version)).collect();
        let _ = writeln!(out, "| {who} | {} new crates: {} | |", names.len(), list(&names));
        who.clear();
    }
    match &group.way_back {
        Some(way @ WayBack::Tried { commands, .. }) => {
            let _ = writeln!(out, "| | The way back: `{}` | {} |", commands.join(" && "), effect(way));
        }
        Some(way) => {
            let _ = writeln!(out, "| | The way back | {} |", effect(way));
        }
        None => {}
    }
}

fn code(words: &[String]) -> String {
    let words: Vec<String> = words.iter().map(|word| format!("`{word}`")).collect();
    list(&words)
}
