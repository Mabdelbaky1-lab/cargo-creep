//! For programs and coding agents. `format` goes up when a field changes its meaning or goes away.

use std::fmt;

use crate::story::{Group, New, On, Story, Update, WayBack, Who};

enum Json {
    Text(String),
    Number(usize),
    Yes(bool),
    Unknown,
    List(Vec<Json>),
    Object(Vec<(&'static str, Json)>),
}

pub fn print(story: &Story) -> String {
    let groups = |own: bool| story.groups.iter().filter(move |group| matches!(group.who, Who::Yours(_)) == own).map(group);
    Json::Object(vec![
        ("format", Json::Number(1)),
        ("from", text(&story.from)),
        ("to", text(&story.to)),
        ("crept_in", Json::List(groups(false).collect())),
        ("asked_for_by_you", Json::List(groups(true).collect())),
        (
            "switched_off",
            Json::List(
                story
                    .switched_off
                    .iter()
                    .map(|off| {
                        Json::Object(vec![("crate", text(&off.name)), ("version", text(&off.version)), ("features", texts(&off.features))])
                    })
                    .collect(),
            ),
        ),
        ("gone", Json::List(story.gone.iter().map(|(name, version)| named(name, version)).collect())),
        ("updated", Json::List(story.updated.iter().map(update).collect())),
        ("new_build_scripts", Json::List(story.new_build_scripts.iter().map(|(name, version)| named(name, version)).collect())),
        (
            "more_than_once",
            Json::List(
                story
                    .twice
                    .iter()
                    .map(|(name, versions)| Json::Object(vec![("crate", text(name)), ("versions", texts(versions))]))
                    .collect(),
            ),
        ),
        ("changed_but_not_used", texts(&story.elsewhere)),
        ("notes", texts(&story.notes)),
    ])
    .to_string()
        + "\n"
}

fn group(group: &Group) -> Json {
    let way_back = match &group.way_back {
        Some(WayBack::Tried { commands, takes_away, of }) => {
            Json::Object(vec![("commands", texts(commands)), ("takes_away", Json::Number(*takes_away)), ("of", Json::Number(*of))])
        }
        Some(WayBack::Blocked { by, yours }) => Json::Object(vec![("blocked_by", text(by)), ("yours", Json::Yes(*yours))]),
        None => Json::Unknown,
    };
    Json::Object(vec![
        ("because_of", who(&group.who)),
        ("way", texts(&group.way)),
        ("features", Json::List(group.features.iter().map(features).collect())),
        ("new_crates", Json::List(group.crates.iter().map(new_crate).collect())),
        ("way_back", way_back),
    ])
}

fn features(on: &On) -> Json {
    Json::Object(vec![
        ("crate", text(&on.name)),
        ("version", text(&on.version)),
        ("features", texts(&on.asked)),
        ("through_those", texts(&on.through)),
        ("also_because_of", Json::List(on.also.iter().map(who).collect())),
        ("way", texts(&on.way)),
    ])
}

fn new_crate(new: &New) -> Json {
    Json::Object(vec![
        ("crate", text(&new.name)),
        ("version", text(&new.version)),
        ("licence", text(&new.licence)),
        ("first_of_licence", Json::Yes(new.first_of_licence)),
        ("proc_macro", Json::Yes(new.proc_macro)),
        ("build_script", new.build_script.map_or(Json::Unknown, Json::Yes)),
        ("also_because_of", Json::List(new.also.iter().map(who).collect())),
        ("way", texts(&new.way)),
    ])
}

fn who(who: &Who) -> Json {
    match who {
        Who::Updated(change) => match update(change) {
            Json::Object(mut fields) => {
                fields.insert(0, ("kind", text("updated")));
                Json::Object(fields)
            }
            other => other,
        },
        Who::Yours(name) => Json::Object(vec![("kind", text("yours")), ("crate", text(name))]),
        Who::Picked { name, version } => Json::Object(vec![("kind", text("unchanged")), ("crate", text(name)), ("version", text(version))]),
        Who::Outside => Json::Object(vec![("kind", text("outside"))]),
    }
}

fn update(update: &Update) -> Json {
    Json::Object(vec![("crate", text(&update.name)), ("from", text(&update.from)), ("to", text(&update.to))])
}

fn named(name: &str, version: &str) -> Json {
    Json::Object(vec![("crate", text(name)), ("version", text(version))])
}

fn text(text: &str) -> Json {
    Json::Text(text.to_owned())
}

fn texts(words: &[String]) -> Json {
    Json::List(words.iter().map(|word| text(word)).collect())
}

impl Json {
    fn write(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        let line = |f: &mut fmt::Formatter<'_>, depth: usize| write!(f, "\n{:1$}", "", depth * 2);
        match self {
            Json::Text(text) => quote(f, text),
            Json::Number(number) => write!(f, "{number}"),
            Json::Yes(yes) => write!(f, "{yes}"),
            Json::Unknown => f.write_str("null"),
            Json::List(items) if items.is_empty() => f.write_str("[]"),
            Json::List(items) => {
                f.write_str("[")?;
                for (at, item) in items.iter().enumerate() {
                    f.write_str(if at == 0 { "" } else { "," })?;
                    line(f, depth + 1)?;
                    item.write(f, depth + 1)?;
                }
                line(f, depth)?;
                f.write_str("]")
            }
            Json::Object(fields) => {
                f.write_str("{")?;
                for (at, (name, value)) in fields.iter().enumerate() {
                    f.write_str(if at == 0 { "" } else { "," })?;
                    line(f, depth + 1)?;
                    quote(f, name)?;
                    f.write_str(": ")?;
                    value.write(f, depth + 1)?;
                }
                line(f, depth)?;
                f.write_str("}")
            }
        }
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, 0)
    }
}

fn quote(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_str("\"")?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            c if c.is_control() => write!(f, "\\u{:04x}", c as u32)?,
            c => write!(f, "{c}")?,
        }
    }
    f.write_str("\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strange_characters_do_not_break_it() {
        assert_eq!(text("a \"b\" \\ c\n").to_string(), r#""a \"b\" \\ c\u000a""#);
    }

    #[test]
    fn an_empty_story_is_still_complete() {
        let json = print(&Story::default());
        for field in ["format", "crept_in", "asked_for_by_you", "switched_off", "gone", "updated", "notes"] {
            assert!(json.contains(&format!("\"{field}\": ")), "{field}");
        }
    }
}
