//! What is told in the end, in plain names and numbers. The three ways of printing it all start here.

#[derive(Debug, Default)]
pub struct Story {
    pub from: String,
    pub to: String,
    /// Everything that is new, sorted by who let it in.
    pub groups: Vec<Group>,
    pub switched_off: Vec<Off>,
    pub gone: Vec<(String, String)>,
    pub updated: Vec<Update>,
    /// Crates that take part in more versions than before.
    pub twice: Vec<(String, Vec<String>)>,
    /// Updated crates that now run a program of their own while they are built, and did not before.
    pub new_build_scripts: Vec<(String, String)>,
    /// Changes in Cargo.lock that this build does not use.
    pub elsewhere: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub name: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// This crate came in another version.
    Updated(Update),
    /// A Cargo.toml of the project asks for it.
    Yours(String),
    /// The same version as before now uses another copy of a crate.
    Picked { name: String, version: String },
    /// Something that this build does not use: tests, or another platform.
    Outside,
}

#[derive(Debug)]
pub struct Group {
    pub who: Who,
    /// The way from the project to the crate that let the others in.
    pub way: Vec<String>,
    pub features: Vec<On>,
    pub crates: Vec<New>,
    pub way_back: Option<WayBack>,
}

/// Features of a crate that was there before.
#[derive(Debug)]
pub struct On {
    pub name: String,
    pub version: String,
    /// Features that somebody asks for.
    pub asked: Vec<String>,
    /// Features that come along with those.
    pub through: Vec<String>,
    pub also: Vec<Who>,
    pub way: Vec<String>,
}

#[derive(Debug)]
pub struct New {
    pub name: String,
    pub version: String,
    pub licence: String,
    /// No other crate had this licence before.
    pub first_of_licence: bool,
    pub proc_macro: bool,
    /// Runs a program of its own while it is built. None: its source was not at hand.
    pub build_script: Option<bool>,
    pub also: Vec<Who>,
    pub way: Vec<String>,
}

#[derive(Debug)]
pub struct Off {
    pub name: String,
    pub version: String,
    pub features: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum WayBack {
    /// Commands that were tried on a copy, how many of the things in the group they take away, and how many
    /// there are.
    Tried { commands: Vec<String>, takes_away: usize, of: usize },
    /// The old version is not possible any more, because this package asks for the new one.
    Blocked { by: String, yours: bool },
}

impl Story {
    /// The groups that the project did not ask for itself.
    pub fn crept_in(&self) -> impl Iterator<Item = &Group> {
        self.groups.iter().filter(|group| !matches!(group.who, Who::Yours(_)))
    }

    pub fn is_quiet(&self) -> bool {
        self.groups.is_empty() && self.switched_off.is_empty() && self.gone.is_empty()
    }
}

impl Group {
    pub fn count_features(&self) -> usize {
        self.features.iter().map(|on| on.asked.len() + on.through.len()).sum()
    }
}
