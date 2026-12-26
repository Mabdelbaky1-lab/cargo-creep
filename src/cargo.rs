//! Everything that is asked of cargo and git.

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::OnceLock,
};

use crate::problem::{Context, Problem, Result};

/// The toolchain of the project, when this program was not started by cargo itself.
static TOOLCHAIN: OnceLock<Option<String>> = OnceLock::new();

/// The cargo that started this program, so that both sides are read by the same version.
pub fn cargo(folder: &Path) -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(folder).env("CARGO_TERM_COLOR", "never").stdin(Stdio::null());
    if let Some(Some(toolchain)) = TOOLCHAIN.get() {
        command.env("RUSTUP_TOOLCHAIN", toolchain);
    }
    command
}

/// Asks rustup which toolchain a project wants. The copy does not hold that wish.
pub fn use_toolchain_of(folder: &Path) {
    let ask_rustup = || {
        let asked = Command::new("rustup").args(["show", "active-toolchain"]).current_dir(folder).output().ok()?;
        let answer = String::from_utf8_lossy(&asked.stdout).into_owned();
        asked.status.success().then(|| answer.split_whitespace().next().map(str::to_owned)).flatten()
    };
    let known = env::var_os("CARGO").is_some() || env::var_os("RUSTUP_TOOLCHAIN").is_some();
    TOOLCHAIN.get_or_init(|| if known { None } else { ask_rustup() });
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
        // Names that are not UTF-8 can stand in a list of files. None of them is one that counts here.
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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
