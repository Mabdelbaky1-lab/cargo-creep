//! For a person at the terminal.

use std::fmt::Write;

use super::{also, effect, headline, list, new_licences, remarks, shortened, updates};
use crate::story::{Group, New, On, Story, WayBack, Who};

/// Colours, or none when the output goes into a file.
#[derive(Clone, Copy)]
pub struct Paint(pub bool);

impl Paint {
    fn with(self, code: &str, text: &str) -> String {
        if self.0 {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
    fn bold(self, text: &str) -> String {
        self.with("1", text)
    }
    fn fresh(self, text: &str) -> String {
        self.with("1;33", text)
    }
    fn warn(self, text: &str) -> String {
        self.with("31", text)
    }
    fn quiet(self, text: &str) -> String {
        self.with("2", text)
    }
    fn command(self, text: &str) -> String {
        self.with("36", text)
    }
}

pub fn print(story: &Story, paint: Paint, paths: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", paint.quiet(&format!("cargo creep: {} against {}", story.to, story.from)));
    let _ = writeln!(out, "\n{}. {}.", paint.bold(&headline(story)), updates(story));

    for group in &story.groups {
        print_group(&mut out, group, paint, paths);
    }

    let mut rest = String::new();
    for off in &story.switched_off {
        let _ = writeln!(rest, "{} {} {}: {}", paint.bold("Switched off in"), off.name, off.version, shortened(&off.features, 12));
    }
    if !story.gone.is_empty() {
        let gone: Vec<String> = story.gone.iter().map(|(name, version)| format!("{name} {version}")).collect();
        let _ = writeln!(rest, "{} {}", paint.bold("Gone:"), shortened(&gone, 12));
    }
    for (name, version) in &story.new_build_scripts {
        let _ = writeln!(rest, "{} {name} {version} now runs a build script and did not before", paint.warn("Look at this:"));
    }
    for (name, versions) in &story.twice {
        let _ = writeln!(rest, "{} {name} {}", paint.bold("More than once in your build now:"), list(versions));
    }
    for licence in new_licences(story) {
        let _ = writeln!(rest, "{} {licence}", paint.bold("New licence in your build:"));
    }
    let quiet: Vec<String> = quiet_updates(story);
    if !quiet.is_empty() {
        let _ = writeln!(rest, "{} {}", paint.quiet("Updated without letting anything in:"), paint.quiet(&shortened(&quiet, 12)));
    }
    if !story.elsewhere.is_empty() {
        let text = format!("Changed in Cargo.lock, but not used by this build: {}", shortened(&story.elsewhere, 6));
        let _ = writeln!(rest, "{}", paint.quiet(&text));
        let _ = writeln!(rest, "{}", paint.quiet("  --target all looks at all platforms, --tests at what only tests use"));
    }
    for note in &story.notes {
        let _ = writeln!(rest, "{} {note}", paint.bold("Note:"));
    }
    if !rest.is_empty() {
        let _ = write!(out, "\n{rest}");
    }
    out
}

fn quiet_updates(story: &Story) -> Vec<String> {
    // Whoever stands on the way to something new did let it through.
    let ways = |group: &Group| {
        group.features.iter().map(|on| on.way.clone()).chain(group.crates.iter().map(|new| new.way.clone())).flatten().collect::<Vec<_>>()
    };
    let on_the_way: Vec<String> = story.groups.iter().flat_map(ways).collect();
    let loud = |name: &str, to: &str| on_the_way.contains(&format!("{name} {to}"));
    let quiet = story.updated.iter().filter(|update| !loud(&update.name, &update.to));
    quiet.map(|update| format!("{} {} → {}", update.name, update.from, update.to)).collect()
}

fn print_group(out: &mut String, group: &Group, paint: Paint, paths: bool) {
    let title = match &group.who {
        Who::Updated(update) => format!("{} {} → {}", paint.bold(&update.name), update.from, paint.bold(&update.to)) + " let in",
        Who::Yours(name) => format!("{} asks for", paint.bold(&format!("Your own {name}"))),
        Who::Picked { name, version } => format!("{} {version}, the same as before, now uses", paint.bold(name)),
        Who::Outside => format!("{} let in", paint.bold("Something outside this build")),
    };
    let _ = writeln!(out, "\n{title}");
    if group.who == Who::Outside {
        let _ = writeln!(out, "  {}", paint.quiet("tests or other platforms ask for it, and resolver 1 switches it on everywhere"));
    }
    if paths && group.way.len() > 1 {
        let _ = writeln!(out, "  {}", paint.quiet(&format!("it is here because of: {}", group.way.join(" → "))));
    }

    let names = group.features.iter().map(|on| (&on.name, &on.version)).chain(group.crates.iter().map(|new| (&new.name, &new.version)));
    let width = names.map(|(name, version)| name.chars().count() + 1 + version.chars().count()).max().unwrap_or(0).min(36);
    for on in &group.features {
        print_features(out, on, width, paint, paths);
    }
    print_crates(out, &group.crates, width, paint, paths);

    match &group.way_back {
        Some(way @ WayBack::Tried { commands, .. }) => {
            let _ =
                writeln!(out, "  The way back: {}  {}", paint.command(&commands.join(" && ")), paint.quiet(&format!("({})", effect(way))));
        }
        Some(way) => {
            let _ = writeln!(out, "  {}", paint.quiet(&format!("The way back: {}", effect(way))));
        }
        None => {}
    }
}

fn print_features(out: &mut String, on: &On, width: usize, paint: Paint, paths: bool) {
    let name = format!("{} {}", on.name, on.version);
    let mut text = paint.fresh(&format!("+ {}", on.asked.join(", ")));
    if !on.through.is_empty() {
        let _ = write!(text, "  and through that {}", shortened(&on.through, 8));
    }
    if let Some(also) = also(&on.also) {
        let _ = write!(text, "  {}", paint.quiet(&format!("({also})")));
    }
    let _ = writeln!(out, "  {name:width$}  {text}");
    print_way(out, &on.way, paint, paths);
}

fn print_crates(out: &mut String, crates: &[New], width: usize, paint: Paint, paths: bool) {
    // What runs code while building comes first, each with a line of its own. Many others share one.
    let (loud, quiet): (Vec<&New>, Vec<&New>) = crates.iter().partition(|new| !remarks(new).is_empty());
    let share = quiet.len() > 4 && !paths;
    for new in loud.iter().chain(quiet.iter().filter(|_| !share)) {
        let name = format!("{} {}", new.name, new.version);
        let mut text = paint.fresh("+ new crate");
        if !remarks(new).is_empty() {
            let _ = write!(text, ", {}", paint.warn(&list(&remarks(new))));
        }
        if let Some(also) = also(&new.also) {
            let _ = write!(text, "  {}", paint.quiet(&format!("({also})")));
        }
        let _ = writeln!(out, "  {name:width$}  {text}");
        print_way(out, &new.way, paint, paths);
    }
    if share {
        let names: Vec<String> = quiet.iter().map(|new| format!("{} {}", new.name, new.version)).collect();
        let more = if loud.is_empty() { "" } else { "more " };
        let _ = writeln!(out, "  {} {}", paint.fresh(&format!("+ {} {more}new crates:", quiet.len())), shortened(&names, 8));
    }
}

fn print_way(out: &mut String, way: &[String], paint: Paint, paths: bool) {
    if paths && way.len() > 1 {
        let _ = writeln!(out, "    {}", paint.quiet(&way.join(" → ")));
    }
}
