//! A copy of everything that decides about versions and features, and of nothing else.
//!
//! Cargo may write to Cargo.lock whenever it reads a project. So it never gets to see the real one. It
//! works in a copy in the folder for temporary files: every Cargo.toml and Cargo.lock, cargo's own
//! settings, and empty stand-ins for the source files that cargo looks for by name.

use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{self, Stdio},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    cargo::{ask, cargo, git, home},
    manifest,
    problem::{Context, Problem, Result},
};

/// Where the project lies on this computer.
pub struct Project {
    /// The Cargo.toml of the workspace.
    manifest: PathBuf,
    /// The top of the git repository, or the folder of the workspace when there is none.
    top: PathBuf,
    in_git: bool,
}

impl Project {
    pub fn find(named: Option<&Path>) -> Result<Self> {
        let here = env::current_dir().context(|| "could not find out the current folder".into())?;
        let mut command = cargo(&here);
        command.args(["locate-project", "--workspace", "--message-format", "plain"]);
        if let Some(manifest) = named {
            command.arg("--manifest-path").arg(manifest);
        }
        let manifest = real(Path::new(ask(&mut command)?.trim()))?;
        let folder = folder_of(&manifest);
        let (top, in_git) = match ask(git(folder).args(["rev-parse", "--show-toplevel"])) {
            Ok(top) => (real(Path::new(top.trim()))?, true),
            Err(_) => (folder.to_owned(), false),
        };
        Ok(Self { manifest, top, in_git })
    }

    /// The full name of a commit, for a tag, a branch or anything else that git understands.
    pub fn commit(&self, name: &str) -> Result<String> {
        if !self.in_git {
            return Err(Problem::new(
                "this project is not in a git repository, so there is nothing to compare with.\n\
                 `cargo creep preview` works without git: it shows what an update would let in",
            ));
        }
        let wanted = format!("{name}^{{commit}}");
        ask(git(&self.top).args(["rev-parse", "--verify", "--quiet", "--end-of-options", &wanted]))
            .map(|commit| commit.trim().to_owned())
            .map_err(|_| Problem::new(format!("git does not know `{name}` here")))
    }
}

pub struct Snapshot {
    /// The copy of the whole disk, so to speak: /home/me/app lies in <mirror>/home/me/app, and a
    /// dependency at ../shared finds its place beside it.
    mirror: PathBuf,
    /// The Cargo.toml of the workspace, in the copy.
    manifest: PathBuf,
    /// Folders that are not part of the commit and had to be taken as they are today.
    pub as_today: Vec<PathBuf>,
}

impl Snapshot {
    /// The project as it lies on the disk now.
    pub fn of_today(project: &Project) -> Result<Self> {
        let snapshot = Self::empty(project)?;
        snapshot.take_folder(&project.top)?;
        // The project may lie in a folder that is skipped, for example below somebody else's `target`.
        snapshot.take_folder(folder_of(&project.manifest))?;
        snapshot.finish(project)
    }

    /// The project as it was in a commit.
    pub fn of_commit(project: &Project, commit: &str) -> Result<Self> {
        let snapshot = Self::empty(project)?;
        snapshot.take_commit(project, commit)?;
        if !snapshot.manifest.is_file() {
            let path = project.manifest.strip_prefix(&project.top).unwrap_or(&project.manifest);
            return Err(Problem::new(format!("there is no {} in {}", path.display(), &commit[..commit.len().min(7)])));
        }
        if !snapshot.lock().is_file() {
            return Err(Problem::new(format!(
                "there is no Cargo.lock in {}, so nobody can say which versions it used.\n\
                 `cargo creep preview` works without one: it shows what an update would let in",
                &commit[..commit.len().min(7)]
            )));
        }
        snapshot.finish(project)
    }

    pub fn folder(&self) -> &Path {
        folder_of(&self.manifest)
    }

    pub fn manifest(&self) -> &Path {
        &self.manifest
    }

    /// Every Cargo.toml in the copy.
    pub fn manifests(&self) -> Vec<PathBuf> {
        manifests_below(&self.mirror)
    }

    pub fn lock(&self) -> PathBuf {
        self.folder().join("Cargo.lock")
    }

    fn empty(project: &Project) -> Result<Self> {
        let mirror = real(&private_folder()?)?;
        let manifest = mirrored(&mirror, &project.manifest);
        Ok(Self { mirror, manifest, as_today: Vec::new() })
    }

    fn finish(mut self, project: &Project) -> Result<Self> {
        self.take_settings(project)?;
        self.take_neighbours(project)?;
        Ok(self)
    }

    fn take_commit(&self, project: &Project, commit: &str) -> Result<()> {
        let list = ask(git(&project.top).args(["ls-tree", "-r", "-z", "--full-tree", commit]))?;
        let mut whole = Vec::new();
        for entry in list.split_terminator('\0') {
            // <mode> <type> <object>\t<path>
            let Some((about, path)) = entry.split_once('\t') else { continue };
            let mut about = about.split(' ');
            let (mode, object) = (about.next().unwrap_or_default(), about.nth(1).unwrap_or_default());
            let copy = mirrored(&self.mirror, &project.top.join(path));
            match keep(path) {
                // A link to a manifest elsewhere in the repository holds only the way there.
                Keep::Whole if mode != "120000" => whole.push((object.to_owned(), copy)),
                Keep::Empty => write(&copy, b"")?,
                _ => {}
            }
        }
        take_objects(&project.top, whole)
    }

    /// Copies what counts from a folder on the disk. What is there already stays.
    fn take_folder(&self, folder: &Path) -> Result<()> {
        let entries = fs::read_dir(folder).context(|| format!("could not look into {}", folder.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Ok(kind) = fs::metadata(&path) else { continue };
            if kind.is_dir() {
                let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
                let is_output = name == "target" || path.join("CACHEDIR.TAG").is_file();
                if !is_link && !is_output && name != ".git" && name != "node_modules" {
                    self.take_folder(&path)?;
                }
                continue;
            }
            let copy = mirrored(&self.mirror, &path);
            if copy.exists() {
                continue;
            }
            match keep(&path.to_string_lossy().replace('\\', "/")) {
                Keep::Whole => {
                    let content = fs::read(&path).context(|| format!("could not read {}", path.display()))?;
                    write(&copy, &content)?;
                }
                Keep::Empty => write(&copy, b"")?,
                Keep::Nothing => {}
            }
        }
        Ok(())
    }

    /// Cargo also reads settings from the folders above the project.
    fn take_settings(&self, project: &Project) -> Result<()> {
        let own = home();
        for above in project.top.ancestors().skip(1).map(|folder| folder.join(".cargo")) {
            if own.as_deref() == Some(above.as_path()) {
                continue;
            }
            for file in ["config.toml", "config"].map(|name| above.join(name)) {
                if let Ok(content) = fs::read(&file) {
                    write(&mirrored(&self.mirror, &file), &content)?;
                }
            }
        }
        Ok(())
    }

    /// Packages that a manifest names by their folder may lie outside the repository or in a submodule.
    fn take_neighbours(&mut self, project: &Project) -> Result<()> {
        let mut open = manifests_below(&mirrored(&self.mirror, &project.top));
        while let Some(copy) = open.pop() {
            let Ok(text) = fs::read_to_string(&copy) else { continue };
            let folder = original(&self.mirror, folder_of(&copy));
            for path in manifest::paths(&text) {
                let wanted = tidy(&folder.join(path));
                if mirrored(&self.mirror, &wanted).join("Cargo.toml").exists() || !wanted.join("Cargo.toml").is_file() {
                    continue;
                }
                let home = workspace_around(&wanted).filter(|home| !project.top.starts_with(home)).unwrap_or(wanted);
                self.take_folder(&home)?;
                open.extend(manifests_below(&mirrored(&self.mirror, &home)));
                self.as_today.push(home);
            }
        }
        Ok(())
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        // What stays behind lies in the folder for temporary files and harms nobody.
        let _ = fs::remove_dir_all(&self.mirror);
    }
}

enum Keep {
    Whole,
    /// Cargo looks only at whether the file is there.
    Empty,
    Nothing,
}

fn keep(path: &str) -> Keep {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    match name {
        "Cargo.toml" | "Cargo.lock" | ".cargo-checksum.json" => Keep::Whole,
        "config.toml" | "config" if folder.rsplit('/').next() == Some(".cargo") => Keep::Whole,
        "lib.rs" | "main.rs" | "build.rs" => Keep::Empty,
        _ if name.strip_suffix(".rs").is_some()
            && folder.split('/').any(|part| matches!(part, "bin" | "examples" | "tests" | "benches")) =>
        {
            Keep::Empty
        }
        _ => Keep::Nothing,
    }
}

/// Reads many files of a commit with one call of git.
fn take_objects(top: &Path, files: Vec<(String, PathBuf)>) -> Result<()> {
    let failed = || "could not read the files of the commit".to_owned();
    let mut child = git(top)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context(|| "could not start git".into())?;
    let (Some(mut names), Some(answers)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Problem::new(failed()));
    };
    let mut objects: Vec<&str> = files.iter().map(|(object, _)| object.as_str()).collect();
    objects.push("");
    let objects = objects.join("\n");
    // Git answers while it is still being asked, so asking has to happen beside reading.
    let asking = thread::spawn(move || names.write_all(objects.as_bytes()));

    let mut answers = BufReader::new(answers);
    for (_, copy) in files {
        // <object> blob <size>\n<content>\n
        let mut head = String::new();
        answers.read_line(&mut head).context(failed)?;
        let size: usize = head.trim_end().rsplit(' ').next().and_then(|size| size.parse().ok()).ok_or_else(|| Problem::new(failed()))?;
        let mut content = vec![0; size + 1];
        answers.read_exact(&mut content).context(failed)?;
        content.pop();
        write(&copy, &content)?;
    }
    let asked = asking.join().is_ok_and(|result| result.is_ok());
    let ended = child.wait().is_ok_and(|status| status.success());
    if asked && ended {
        Ok(())
    } else {
        Err(Problem::new(failed()))
    }
}

/// A new folder that only this user can look into.
fn private_folder() -> Result<PathBuf> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
    let folder = env::temp_dir().join(format!("cargo-creep-{}-{now:x}", process::id()));
    #[allow(unused_mut)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&folder).context(|| format!("could not make the folder {}", folder.display()))?;
    Ok(folder)
}

fn write(file: &Path, content: &[u8]) -> Result<()> {
    let failed = || format!("could not write {}", file.display());
    fs::create_dir_all(folder_of(file)).context(failed)?;
    fs::write(file, content).context(failed)
}

fn manifests_below(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(manifests_below(&path));
        } else if entry.file_name() == "Cargo.toml" {
            found.push(path);
        }
    }
    found
}

fn workspace_around(package: &Path) -> Option<PathBuf> {
    let is_workspace = |folder: &&Path| fs::read_to_string(folder.join("Cargo.toml")).is_ok_and(|text| manifest::is_workspace(&text));
    package.ancestors().find(is_workspace).map(Path::to_owned)
}

fn real(path: &Path) -> Result<PathBuf> {
    path.canonicalize().context(|| format!("could not find {}", path.display()))
}

fn folder_of(file: &Path) -> &Path {
    file.parent().unwrap_or(file)
}

/// The place of a real path in the copy.
fn mirrored(mirror: &Path, path: &Path) -> PathBuf {
    let mut copy = mirror.to_owned();
    for part in path.components() {
        match part {
            // C: becomes a folder named C.
            Component::Prefix(drive) => copy.push(drive.as_os_str().to_string_lossy().replace([':', '\\', '?'], "")),
            Component::Normal(name) => copy.push(name),
            Component::RootDir | Component::CurDir | Component::ParentDir => {}
        }
    }
    copy
}

/// The way back from the copy to the real path.
fn original(mirror: &Path, copy: &Path) -> PathBuf {
    let inside = copy.strip_prefix(mirror).unwrap_or(copy);
    if cfg!(windows) {
        let mut parts = inside.components();
        let drive = parts.next().map(|drive| drive.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
        PathBuf::from(format!("{drive}:\\")).join(parts.as_path())
    } else {
        Path::new("/").join(inside)
    }
}

/// Takes `..` out of a path without asking the disk.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                tidy.pop();
            }
            Component::CurDir => {}
            _ => tidy.push(part),
        }
    }
    tidy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_what_cargo_reads() {
        let whole = ["Cargo.toml", "crates/a/Cargo.toml", "Cargo.lock", ".cargo/config.toml", "vendor/a/.cargo-checksum.json"];
        let empty = ["src/lib.rs", "a/build.rs", "src/bin/tool.rs", "examples/show/main.rs", "tests/all.rs"];
        let nothing = ["src/secret.rs", "README.md", "config.toml", ".env", "src/config"];
        assert!(whole.iter().all(|path| matches!(keep(path), Keep::Whole)));
        assert!(empty.iter().all(|path| matches!(keep(path), Keep::Empty)));
        assert!(nothing.iter().all(|path| matches!(keep(path), Keep::Nothing)));
    }

    #[cfg(unix)]
    #[test]
    fn finds_the_way_into_the_copy_and_back() {
        let mirror = Path::new("/tmp/copy");
        let real = Path::new("/home/me/app");
        assert_eq!(mirrored(mirror, real), Path::new("/tmp/copy/home/me/app"));
        assert_eq!(original(mirror, &mirrored(mirror, real)), real);
        assert_eq!(tidy(&real.join("../shared/./x")), Path::new("/home/me/shared/x"));
    }
}
