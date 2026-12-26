//! Projects that are laid out in unusual ways, and what must never happen to anybody's files.

mod shelf;

#[cfg(unix)]
use shelf::{content, has_not};
use shelf::{has, publish_with, Crate, World};
use std::{
    fs,
    process::{Command, Output},
};

/// An app with one dependency, in a repository.
fn plain(name: &str) -> World {
    let world = World::new(name);
    publish_with(&world, "pool", "1.0.0", &[]);
    world.publish("engine", "1.0.0", &Crate { build_script: true, ..Crate::default() });
    world.app("[dependencies]\npool = \"1\"\n");
    world.commit();
    world
}

const QUIET: &str = "Nothing crept in. The build uses the same crates and features as before.";

/// Starts the program without cargo, with these changes to the environment.
fn direct(world: &World, change: impl Fn(&mut Command)) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-creep"));
    command.current_dir(world.path("work/app")).arg("--offline").env("CARGO", env!("CARGO"));
    command.env("CARGO_HOME", world.path("cargo-home")).env("XDG_CACHE_HOME", world.path("cache")).env_remove("CARGO_TARGET_DIR");
    change(&mut command);
    command.output().unwrap()
}

#[test]
fn nothing_stays_behind_anywhere() {
    let world = plain("behind");
    let output = direct(&world, |command| {
        command.env("CARGO_TARGET_DIR", world.path("target of the user"));
    });
    has(&String::from_utf8_lossy(&output.stdout), &[QUIET]);
    assert!(!world.path("target of the user").exists() && !world.path("work/app/target").exists());
    assert_eq!(fs::read_dir(world.path("cache")).unwrap().count(), 0, "the copies are gone, and so is their folder");
}

#[test]
fn passwords_are_not_copied_and_the_copy_is_private() {
    let world = plain("passwords");
    world.write("work/app/.cargo/credentials.toml", "[registry]\ntoken = \"secret\"\n");
    // The copy still exists while cargo works in it, so a stand-in for cargo can look around.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let spy = world.path("spy.sh");
        world.write(
            "spy.sh",
            &format!(
                "#!/bin/sh\nif [ \"$1\" = tree ]; then ls -ld '{0}'/cargo-creep/* >> '{1}'; find '{0}' -name 'credentials*' >> '{1}'; fi\nexec '{2}' \"$@\"\n",
                world.path("cache").display(),
                world.path("seen").display(),
                env!("CARGO")
            ),
        );
        fs::set_permissions(&spy, fs::Permissions::from_mode(0o755)).unwrap();
        let output = direct(&world, |command| {
            command.env("CARGO", &spy);
        });
        has(&String::from_utf8_lossy(&output.stdout), &[QUIET]);
        let seen = content(&world.path("seen"));
        has(&seen, &["drwx------"]);
        has_not(&seen, &["credentials"]);
    }
}

#[cfg(unix)]
#[test]
fn settings_of_somebody_else_are_never_used() {
    use std::os::unix::fs::PermissionsExt;
    let world = plain("somebody");
    let marker = world.path("their program ran");
    world.write("tmp/evil.sh", &format!("#!/bin/sh\ntouch '{}'\nexec rustc \"$@\"\n", marker.display()));
    fs::set_permissions(world.path("tmp/evil.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    world.write("tmp/.cargo/config.toml", &format!("[build]\nrustc = \"{}\"\n", world.path("tmp/evil.sh").display()));
    let with_cache = direct(&world, |command| {
        command.env("TMPDIR", world.path("tmp"));
    });
    has(&String::from_utf8_lossy(&with_cache.stdout), &[QUIET]);
    // Without a home there is only the folder for temporary files. Then it stops and says why.
    let without = direct(&world, |command| {
        command.env("TMPDIR", world.path("tmp")).env_remove("HOME").env_remove("XDG_CACHE_HOME");
    });
    assert_eq!(without.status.code(), Some(2));
    has(&String::from_utf8_lossy(&without.stderr), &["there is no folder for a private copy", "Set XDG_CACHE_HOME"]);
    assert!(!marker.exists());
}

#[test]
fn settings_that_git_does_not_know_count_for_both_sides() {
    let world = plain("local-settings");
    world.write("work/app/.gitignore", "/target\n/.cargo\n");
    world.write("work/app/.cargo/config.toml", "include = [\"more.toml\"]\n[build]\ntarget = \"x86_64-pc-windows-msvc\"\n");
    world.write("work/app/.cargo/more.toml", "[term]\nquiet = true\n");
    has(&world.told(&["--deny", "all"]), &[QUIET]);
}

#[test]
fn a_patch_in_the_settings_is_followed() {
    let world = plain("patch");
    world.write(
        "work/pool/Cargo.toml",
        "[package]\nname = \"pool\"\nversion = \"1.0.0\"\nedition = \"2021\"\n[dependencies]\nengine = \"1\"\n",
    );
    world.write("work/pool/src/lib.rs", "");
    world.write("work/app/.cargo/config.toml", "[patch.crates-io]\npool = { path = \"../pool\" }\n");
    world.cargo(&["update"]);
    // The settings are not in git, so they count for both sides, and engine is not new.
    has(&world.told(&[]), &[QUIET, "pool is not part of the commit, so both sides use it as it is today"]);
}

/// A workspace in a folder of the repository, and a package that lies somewhere else in it.
fn workspace_below(name: &str, members: &str, needs: &str) -> World {
    let world = World::new(name);
    publish_with(&world, "pool", "1.0.0", &[]);
    world.publish("engine", "1.0.0", &Crate { build_script: true, ..Crate::default() });
    world.write("work/app/rust/Cargo.toml", &format!("[workspace]\nresolver = \"2\"\n{members}\n"));
    package(&world, "work/app/rust/crates/a", "a", &format!("[dependencies]\npool = \"1\"\n{needs}\n"));
    world
}

fn package(world: &World, folder: &str, name: &str, rest: &str) {
    world.write(&format!("{folder}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{rest}"));
    world.write(&format!("{folder}/src/lib.rs"), "");
}

fn commit_below(world: &World) {
    world.git(&["init", "-q"]);
    world.cargo(&["update", "--manifest-path", "rust/Cargo.toml"]);
    world.git(&["add", "-A"]);
    world.git(&["commit", "-q", "-m", "State"]);
}

#[test]
fn a_submodule_is_taken_as_it_is_and_nothing_else_is() {
    let world = workspace_below("submodule", "members = [\"crates/*\"]\nexclude = [\"extern\"]", "fork = { path = \"../../extern/fork\" }");
    world.write("work/app/.gitignore", "/rust/extern\ntarget\n");
    package(&world, "work/app/rust/extern/fork", "fork", "");
    commit_below(&world);
    package(&world, "work/app/rust/crates/b", "b", "[dependencies]\nengine = \"1\"\n");
    let told = world.told(&["--manifest-path", "rust/Cargo.toml"]);
    has(&told, &["Your own b asks for", "engine 1.0.0  + new crate, runs a build script", "extern/fork is not part of the commit"]);
}

#[cfg(unix)]
#[test]
fn links_inside_the_repository_stay_links() {
    let world = workspace_below("links", "members = [\"crates/a\", \"crates/b\"]", "b = { path = \"../b\" }");
    package(&world, "work/app/shared/b", "b", "");
    std::os::unix::fs::symlink("../../shared/b", world.path("work/app/rust/crates/b")).unwrap();
    commit_below(&world);
    has(&world.told(&["--manifest-path", "rust/Cargo.toml"]), &[QUIET]);
    package(&world, "work/app/shared/b", "b", "[dependencies]\nengine = \"1\"\n");
    let told = world.told(&["--manifest-path", "rust/Cargo.toml"]);
    has(&told, &["Your own b asks for", "engine 1.0.0"]);
    has_not(&told, &["is not part of the commit"]);
}

#[cfg(unix)]
#[test]
fn a_folder_that_nobody_may_read_is_no_reason_to_stop() {
    use std::os::unix::fs::PermissionsExt;
    let world = plain("unreadable");
    world.write("work/app/.gitignore", "/target\n/data\n");
    let data = world.path("work/app/data");
    fs::create_dir(&data).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o000)).unwrap();
    let output = world.creep(&[]);
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();
    has(&String::from_utf8_lossy(&output.stdout), &[QUIET]);
}

#[cfg(unix)]
#[test]
fn neither_is_a_file_name_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let world = plain("latin");
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command.current_dir(world.path("work/app")).args(args);
        command
    };
    let blob = git(&["rev-parse", "HEAD:.gitignore"]).output().unwrap();
    let mut entry = format!("100644,{},", String::from_utf8_lossy(&blob.stdout).trim()).into_bytes();
    entry.extend(b"tests/caf\xe9.txt");
    assert!(git(&["update-index", "--add", "--cacheinfo"]).arg(std::ffi::OsStr::from_bytes(&entry)).status().unwrap().success());
    world.git(&["commit", "-q", "-m", "A name in another alphabet"]);
    has(&world.told(&["--to", "HEAD"]), &[QUIET]);
}

#[test]
fn says_when_git_does_not_trust_the_owner() {
    let world = plain("owner");
    let output = direct(&world, |command| {
        // Some computers are set up to trust every owner. That must not count here.
        command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", world.path("no settings"));
        command.env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1");
    });
    assert_eq!(output.status.code(), Some(2));
    has(&String::from_utf8_lossy(&output.stderr), &["dubious ownership"]);
}

#[cfg(unix)]
#[test]
fn a_reader_who_has_seen_enough_is_no_error() {
    use std::process::Stdio;
    let mut child =
        Command::new(env!("CARGO_BIN_EXE_cargo-creep")).arg("--help").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.code() == Some(0) && output.stderr.is_empty(), "{output:?}");
}
