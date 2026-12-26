//! What stands on the command line.

use std::path::PathBuf;

use crate::problem::{Problem, Result};

pub const HELP: &str = "\
See which Cargo features crept in after an update, and which crate let them in.

Usage:
  cargo creep [OPTIONS]                       your files against the last commit
  cargo creep preview [CRATE]... [OPTIONS]    what `cargo update` would let in, before you run it

What to compare:
      --from <REV>       Start from this commit, tag or branch [default: HEAD]
      --to <REV>         Look at this commit instead of your files as they are now
      --tests            Include what only tests, examples and benches use
      -- <FLAGS>...      With preview: hand these flags to `cargo update`

What to print:
      --paths            Show the way from your project to everything that crept in
      --json             For programs and coding agents
      --markdown         For pull requests
      --color <WHEN>     auto, always or never [default: auto]

For CI:
      --deny <WHAT>      End with exit code 1 when something crept in:
                         features, crates, build-scripts or all (several with commas)

Handed on to cargo:
  -p, --package <SPEC>   Look at this package alone [default: the whole workspace]
      --exclude <SPEC>
  -F, --features <LIST>
      --all-features
      --no-default-features
      --target <TRIPLE>  Another platform than this one, or `all`
      --manifest-path <PATH>
      --offline

  -h, --help
  -V, --version

Your files are never changed: cargo works in a copy.
";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// What to hand to `cargo update`, when this is a preview.
    pub preview: Option<Vec<String>>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub tests: bool,
    pub paths: bool,
    pub format: Format,
    pub color: Color,
    pub deny: Vec<Deny>,
    pub manifest: Option<PathBuf>,
    pub offline: bool,
    /// Which packages, features and platforms cargo should look at.
    pub selection: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Terminal,
    Markdown,
    Json,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deny {
    Features,
    Crates,
    BuildScripts,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Wish {
    Compare(Box<Options>),
    Help,
    Version,
}

/// Reads the arguments without the name of the program.
pub fn read(args: impl IntoIterator<Item = String>) -> Result<Wish> {
    let mut args = args.into_iter().peekable();
    // `cargo creep` starts this program with its own name as the first argument.
    args.next_if(|first| first == "creep");

    let mut options = Options::default();
    let mut whole_workspace = true;
    while let Some(arg) = args.next() {
        let (name, mut inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_owned(), Some(value.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut value = || inline.take().or_else(|| args.next()).ok_or_else(|| Problem::new(format!("{name} needs a value")));
        match name.as_str() {
            "-h" | "--help" => return Ok(Wish::Help),
            "-V" | "--version" => return Ok(Wish::Version),
            "--from" => options.from = Some(value()?),
            "--to" => options.to = Some(value()?),
            "--tests" => options.tests = true,
            "--paths" => options.paths = true,
            "--json" => options.format = Format::Json,
            "--markdown" => options.format = Format::Markdown,
            "--color" => {
                options.color = match value()?.as_str() {
                    "auto" => Color::Auto,
                    "always" => Color::Always,
                    "never" => Color::Never,
                    other => return Err(Problem::new(format!("--color can be auto, always or never, not `{other}`"))),
                }
            }
            "--deny" => {
                for what in value()?.split(',') {
                    match what.trim() {
                        "features" => options.deny.push(Deny::Features),
                        "crates" => options.deny.push(Deny::Crates),
                        "build-scripts" => options.deny.push(Deny::BuildScripts),
                        "all" => options.deny.extend([Deny::Features, Deny::Crates, Deny::BuildScripts]),
                        other => return Err(Problem::new(format!("--deny can be features, crates, build-scripts or all, not `{other}`"))),
                    }
                }
            }
            "--manifest-path" => options.manifest = Some(value()?.into()),
            "--offline" => options.offline = true,
            "-p" | "--package" => {
                whole_workspace = false;
                options.selection.extend(["--package".to_owned(), value()?]);
            }
            "--workspace" | "--all-features" | "--no-default-features" => {
                whole_workspace |= name == "--workspace";
                if name != "--workspace" {
                    options.selection.push(name);
                }
            }
            "-F" | "--features" => options.selection.extend(["--features".to_owned(), value()?]),
            "--exclude" | "--target" => {
                let value = value()?;
                options.selection.extend([name, value]);
            }
            "--" if options.preview.is_some() => {
                options.preview.get_or_insert_with(Vec::new).extend(args.by_ref());
            }
            "preview" if options.preview.is_none() => options.preview = Some(Vec::new()),
            _ => match &mut options.preview {
                Some(crates) if !arg.starts_with('-') => crates.push(arg),
                _ => return Err(Problem::new(format!("`{arg}` is not known here. `cargo creep --help` shows what is"))),
            },
        }
    }

    if options.preview.is_some() && (options.from.is_some() || options.to.is_some()) {
        return Err(Problem::new("preview compares your files with themselves after an update, so --from and --to do not fit"));
    }
    if whole_workspace {
        options.selection.insert(0, "--workspace".to_owned());
    }
    Ok(Wish::Compare(Box::new(options)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(line: &str) -> Options {
        match read(line.split_whitespace().map(str::to_owned)) {
            Ok(Wish::Compare(options)) => *options,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn works_as_a_cargo_command_and_alone() {
        assert_eq!(options("creep --tests"), options("--tests"));
    }

    #[test]
    fn values_come_with_a_space_or_with_an_equals_sign() {
        assert_eq!(options("--from v1 --to v2"), options("--from=v1 --to=v2"));
    }

    #[test]
    fn looks_at_the_whole_workspace_unless_a_package_is_named() {
        assert_eq!(options("").selection, ["--workspace"]);
        assert_eq!(options("-p app").selection, ["--package", "app"]);
        assert_eq!(options("--target all").selection, ["--workspace", "--target", "all"]);
    }

    #[test]
    fn preview_takes_crates_and_flags_for_cargo_update() {
        let options = options("creep preview serde --json -- --recursive");
        assert_eq!(options.preview.as_deref().unwrap(), ["serde", "--recursive"]);
        assert_eq!(options.format, Format::Json);
        assert_eq!(super::tests::options("--json preview serde -- --recursive"), options);
    }

    #[test]
    fn a_mistake_is_named() {
        for (line, word) in [("--form v1", "--form"), ("--from", "needs a value"), ("--deny stuff", "stuff"), ("serde", "serde")] {
            let problem = read(line.split_whitespace().map(str::to_owned)).unwrap_err().to_string();
            assert!(problem.contains(word), "{line}: {problem}");
        }
    }
}
