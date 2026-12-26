//! Everything that is asked of cargo and git.

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use crate::problem::{Context, Problem, Result};

/// The cargo that started this program, so that both sides are read by the same version.
pub fn cargo(folder: &Path) -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(folder).env("CARGO_TERM_COLOR", "never").stdin(Stdio::null());
    command
}

pub fn git(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(folder).env("GIT_OPTIONAL_LOCKS", "0").stdin(Stdio::null());
    command
}

/// Runs a command and gives back what it printed. When it fails, its own words explain it best.
pub fn ask(command: &mut Command) -> Result<String> {
    let output = run(command)?;
    if output.status.success() {
        String::from_utf8(output.stdout).context(|| format!("{} printed something that is not text", name(command)))
    } else {
        Err(Problem::new(format!("{} said:\n{}", name(command), complaint(&output))))
    }
}

pub fn run(command: &mut Command) -> Result<Output> {
    command.output().context(|| format!("could not start {}", name(command)))
}

pub fn complaint(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
}

fn name(command: &Command) -> String {
    let program = Path::new(command.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    // `git -C <folder> show` and `cargo tree`: the word that says what it does.
    let mut words = command.get_args().map(|word| word.to_string_lossy());
    let first = words.next().unwrap_or_default();
    let what = if first == "-C" { words.nth(1).unwrap_or_default() } else { first };
    format!("{program} {what}")
}

pub fn home() -> Option<PathBuf> {
    env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| {
        let user = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"))?;
        Some(PathBuf::from(user).join(".cargo"))
    })
}
