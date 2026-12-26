//! For a pull request.

use std::fmt::Write;

use super::{also, headline, list, remarks, shortened, updates};
use crate::story::{Group, Story, Who};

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
    };
    for on in &group.features {
        let mut what = format!("`{}` {}: {}", on.name, on.version, code(&on.asked));
        if !on.through.is_empty() {
            let _ = write!(what, "<br>and through that {}", code(&on.through));
        }
        let _ = writeln!(out, "| {who} | {what} | {} |", also(&on.also).unwrap_or_default());
        who.clear();
    }
    for new in &group.crates {
        let good_to_know: Vec<String> = remarks(new).into_iter().chain(also(&new.also)).collect();
        let _ = writeln!(out, "| {who} | new crate `{}` {} | {} |", new.name, new.version, good_to_know.join(", "));
        who.clear();
    }
    if let Some(way_back) = &group.way_back {
        let effect = if way_back.takes_away == way_back.of {
            "takes all of it away".to_owned()
        } else {
            format!("takes {} of {} away", way_back.takes_away, way_back.of)
        };
        let _ = writeln!(out, "| | The way back: `{}` | tried on a copy: {effect} |", way_back.command);
    }
}

fn code(words: &[String]) -> String {
    let words: Vec<String> = words.iter().map(|word| format!("`{word}`")).collect();
    list(&words)
}
