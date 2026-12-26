//! A copy of everything that decides about versions and features, and of nothing else.
//!
//! Cargo may write to Cargo.lock whenever it reads a project. So it never gets to see the real one. It
//! works in a copy: every Cargo.toml and Cargo.lock, cargo's own settings, and empty stand-ins for the source
//! files that cargo looks for by name.

use std::{
    env,
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf, Prefix},
    process::{self, Command, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    cargo::{ask, cargo, complaint, git, home, run, use_toolchain_of},
    manifest,
    problem::{Context, Problem, Result},
};

/// Where the project lies on this computer.
pub struct Project {
    /// The Cargo.toml of the workspace.
    manifest: PathBuf,
    /// The top of the git repository, or the folder of the workspace when there is none.
    top: PathBuf,
    /// Why there is no git repository.
    no_git: Option<String>,
}

impl Project {
    pub fn find(named: Option<&Path>) -> Result<Self> {
        let here = env::current_dir().context(|| "could not find out the current folder".into())?;
        use_toolchain_of(named.map_or(here.as_path(), folder_of));
        let mut command = cargo(&here);
        command.args(["locate-project", "--workspace", "--message-format", "plain"]);
        if let Some(manifest) = named {
            command.arg("--manifest-path").arg(manifest);
        }
        let manifest = real(Path::new(ask(&mut command)?.trim()))?;
        let folder = folder_of(&manifest).to_owned();
        let found = run(git(&folder).args(["rev-parse", "--show-toplevel"]));
        let (top, no_git) = match found {
            Ok(output) if output.status.success() => (real(Path::new(String::from_utf8_lossy(&output.stdout).trim()))?, None),
            Ok(output) => (folder, Some(complaint(&output))),
            Err(problem) => (folder, Some(problem.to_string())),
        };
        Ok(Self { manifest, top, no_git })
    }

    /// The full name of a commit, for a tag, a branch or anything else that git understands.
    pub fn commit(&self, name: &str) -> Result<String> {
        if let Some(reason) = &self.no_git {
            return Err(Problem::new(format!(
                "there is no git repository to compare with. Git said:\n{reason}\n\
                 `cargo creep preview` works without git: it shows what an update would let in"
            )));
        }
        let wanted = format!("{name}^{{commit}}");
        ask(git(&self.top).args(["rev-parse", "--verify", "--quiet", "--end-of-options", &wanted]))
            .map(|commit| commit.trim().to_owned())
            .map_err(|_| Problem::new(format!("git does not know `{name}` here")))
    }

    fn is_tracked(&self, file: &Path) -> bool {
        self.no_git.is_none() && ask(git(&self.top).args(["ls-files", "--error-unmatch", "--"]).arg(file)).is_ok()
    }
}

pub struct Snapshot {
    /// The copy of the whole disk, so to speak: /home/me/app lies in <mirror>/home/me/app, and a
    /// dependency at ../shared finds its place beside it.
    mirror: PathBuf,
    /// The Cargo.toml of the workspace, in the copy.
    manifest: PathBuf,
    offline: bool,
    /// Folders that are not part of the commit and had to be taken as they are today.
    pub as_today: Vec<PathBuf>,
}

impl Snapshot {
    /// The project as it lies on the disk now.
    pub fn of_today(project: &Project, offline: bool) -> Result<Self> {
        let snapshot = Self::empty(project, offline)?;
        fs::read_dir(&project.top).context(|| format!("could not look into {}", project.top.display()))?;
        snapshot.take_folder(project, &project.top)?;
        // The project may lie in a folder that is skipped, for example below somebody else's `target`.
        snapshot.take_folder(project, folder_of(&project.manifest))?;
        snapshot.finish(project)
    }

    /// The project as it was in a commit.
    pub fn of_commit(project: &Project, commit: &str, offline: bool) -> Result<Self> {
        let snapshot = Self::empty(project, offline)?;
        snapshot.take_commit(project, commit)?;
        let short = &commit[..commit.len().min(7)];
        if !snapshot.manifest.is_file() {
            let path = project.manifest.strip_prefix(&project.top).unwrap_or(&project.manifest);
            return Err(Problem::new(format!("there is no {} in {short}", path.display())));
        }
        if !snapshot.lock().is_file() {
            return Err(Problem::new(format!(
                "there is no Cargo.lock in {short}, so nobody can say which versions it used.\n\
                 `cargo creep preview` works without one: it shows what an update would let in"
            )));
        }
        snapshot.finish(project)
    }

    /// A call of cargo that looks at this copy and leaves nothing outside of it.
    pub fn cargo(&self, what: &str) -> Command {
        let folder = folder_of(&self.manifest);
        let mut command = cargo(folder);
        command.env("CARGO_TARGET_DIR", folder.join("target"));
        command.arg(what).arg("--manifest-path").arg(&self.manifest).args(self.offline.then_some("--offline"));
        command
    }

    pub fn offline(&self) -> bool {
        self.offline
    }

    /// Every Cargo.toml in the copy.
    pub fn manifests(&self) -> Vec<PathBuf> {
        manifests_below(&self.mirror)
    }

    pub fn lock(&self) -> PathBuf {
        folder_of(&self.manifest).join("Cargo.lock")
    }

    /// What stands in Cargo.lock, or nothing when there is none.
    pub fn lock_text(&self) -> String {
        fs::read_to_string(self.lock()).unwrap_or_default()
    }

    fn empty(project: &Project, offline: bool) -> Result<Self> {
        let mirror = real(&private_folder()?)?;
        let manifest = mirrored(&mirror, &project.manifest);
        Ok(Self { mirror, manifest, offline, as_today: Vec::new() })
    }

    fn finish(mut self, project: &Project) -> Result<Self> {
        self.take_settings(project)?;
        self.take_neighbours(project)?;
        Ok(self)
    }

    fn take_commit(&self, project: &Project, commit: &str) -> Result<()> {
        let list = ask(git(&project.top).args(["ls-tree", "-r", "-z", "--full-tree", commit]))?;
        let (mut whole, mut links) = (Vec::new(), Vec::new());
        for entry in list.split_terminator('\0') {
            // <mode> <type> <object>\t<path>
            let Some((about, path)) = entry.split_once('\t') else { continue };
            let mut about = about.split(' ');
            let (mode, object) = (about.next().unwrap_or_default(), about.nth(1).unwrap_or_default());
            let real = project.top.join(path);
            if mode == "120000" {
                links.push((object.to_owned(), real));
                continue;
            }
            match keep(path) {
                Keep::Whole => whole.push((object.to_owned(), real)),
                Keep::Empty => write(&mirrored(&self.mirror, &real), b"")?,
                Keep::Nothing => {}
            }
        }
        for (file, content) in read_objects(&project.top, whole)? {
            write(&mirrored(&self.mirror, &file), &content)?;
        }
        for (link, target) in read_objects(&project.top, links)? {
            self.take_link(project, &link, Path::new(&*String::from_utf8_lossy(&target)));
        }
        Ok(())
    }

    /// Copies what counts from a folder on the disk. What is there already stays.
    fn take_folder(&self, project: &Project, folder: &Path) -> Result<()> {
        // A folder that nobody may read, such as the files of a database, holds nothing for cargo either.
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            if let Ok(target) = fs::read_link(&path) {
                if self.take_link(project, &path, &target) {
                    continue;
                }
            }
            let Ok(kind) = fs::metadata(&path) else { continue };
            if kind.is_dir() {
                let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
                let is_output = name == "target" || path.join("CACHEDIR.TAG").is_file();
                if !is_link && !is_output && name != ".git" && name != "node_modules" {
                    self.take_folder(project, &path)?;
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

    /// Makes the same link in the copy, when it stays inside the repository. Says whether it did.
    fn take_link(&self, project: &Project, link: &Path, target: &Path) -> bool {
        let inside = target.is_relative() && tidy(&folder_of(link).join(target)).starts_with(&project.top);
        inside && make_link(target, &mirrored(&self.mirror, link))
    }

    /// Cargo also reads settings from the folders above the project. And settings that git does not know belong
    /// to this computer, so they count for both sides.
    fn take_settings(&self, project: &Project) -> Result<()> {
        let own = home();
        for folder in folder_of(&project.manifest).ancestors() {
            let settings = folder.join(".cargo");
            if own.as_deref() == Some(settings.as_path()) {
                continue;
            }
            for file in fs::read_dir(settings).into_iter().flatten().flatten().map(|entry| entry.path()) {
                let copy = mirrored(&self.mirror, &file);
                let counts = matches!(keep(&file.to_string_lossy().replace('\\', "/")), Keep::Whole);
                if !counts || copy.exists() || !file.is_symlink() && project.is_tracked(&file) {
                    continue;
                }
                if let Ok(content) = fs::read(&file) {
                    write(&copy, &content)?;
                }
            }
        }
        Ok(())
    }

    /// Packages that somebody names by their folder may lie outside the repository or in a submodule.
    fn take_neighbours(&mut self, project: &Project) -> Result<()> {
        let mut open = files_below(&self.mirror, &|path| matches!(keep(path), Keep::Whole) && has_extension(path, "toml"));
        while let Some(copy) = open.pop() {
            let Ok(text) = fs::read_to_string(&copy) else { continue };
            // What stands in .cargo/config.toml counts from the folder that holds .cargo.
            let folder = original(&self.mirror, folder_of(&copy));
            let folder = if folder.ends_with(".cargo") { folder_of(&folder).to_owned() } else { folder };
            // What `cargo vendor` has made may be hidden from git.
            for vendored in manifest::folders(&text, "directory").iter().map(|path| tidy(&folder.join(path))) {
                if !mirrored(&self.mirror, &vendored).exists() && vendored.is_dir() {
                    self.take_folder(project, &vendored)?;
                    self.as_today.push(vendored);
                }
            }
            for path in manifest::folders(&text, "path") {
                let wanted = tidy(&folder.join(path));
                let copy = mirrored(&self.mirror, &wanted);
                if copy.join("Cargo.toml").exists() || !wanted.join("Cargo.toml").is_file() {
                    continue;
                }
                // It may need the Cargo.toml of its own workspace. One inside the repository is there already.
                let apart = |home: &PathBuf| !project.top.starts_with(home) && !home.starts_with(&project.top);
                let home = workspace_around(&wanted).filter(apart).filter(|home| !self.as_today.contains(home)).unwrap_or(wanted);
                self.take_folder(project, &home)?;
                if copy.join("Cargo.toml").exists() {
                    open.extend(manifests_below(&mirrored(&self.mirror, &home)));
                    self.as_today.push(home);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.mirror);
        // The folder for all copies goes too when this was the last one. Otherwise it stays.
        let _ = self.mirror.parent().filter(|parent| parent.ends_with(NAME)).map(fs::remove_dir);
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
    let is = |extension| has_extension(name, extension);
    match name {
        "Cargo.toml" | "Cargo.lock" | ".cargo-checksum.json" => Keep::Whole,
        // Settings can include other files. The one with the passwords is none of them.
        _ if folder.rsplit('/').next() == Some(".cargo") && (name == "config" || is("toml") && name != "credentials.toml") => Keep::Whole,
        "lib.rs" | "main.rs" | "build.rs" => Keep::Empty,
        _ if is("rs") && folder.split('/').any(|part| matches!(part, "bin" | "examples" | "tests" | "benches")) => Keep::Empty,
        _ => Keep::Nothing,
    }
}

fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path).extension().is_some_and(|found| found == extension)
}

/// Reads many files of a commit with one call of git.
fn read_objects(top: &Path, files: Vec<(String, PathBuf)>) -> Result<Vec<(PathBuf, Vec<u8>)>> {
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
    let mut contents = Vec::new();
    for (_, file) in files {
        // <object> blob <size>\n<content>\n
        let mut head = String::new();
        answers.read_line(&mut head).context(failed)?;
        let size = head.trim_end().rsplit(' ').next().and_then(|size| size.parse::<usize>().ok());
        let mut content = vec![0; size.ok_or_else(|| Problem::new(failed()))? + 1];
        answers.read_exact(&mut content).context(failed)?;
        content.pop();
        contents.push((file, content));
    }
    let asked = asking.join().is_ok_and(|result| result.is_ok());
    let ended = child.wait().is_ok_and(|status| status.success());
    if asked && ended {
        Ok(contents)
    } else {
        Err(Problem::new(failed()))
    }
}

/// The name of the folder that holds all copies.
const NAME: &str = "cargo-creep";

/// A new folder that only this user can look into.
///
/// Cargo reads settings from every folder above the one it works in, and settings can name programs to start.
/// So the copy must not lie below a folder where others can write, such as /tmp.
fn private_folder() -> Result<PathBuf> {
    let base = cache().map(|cache| cache.join(NAME)).filter(|base| fs::create_dir_all(base).is_ok());
    let base = base.map_or_else(guarded_temporary_folder, Ok)?;
    remove_leftovers(&base);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos());
    let folder = base.join(format!("{}-{now:x}", process::id()));
    #[allow(unused_mut)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&folder).context(|| format!("could not make the folder {}", folder.display()))?;
    Ok(folder)
}

/// Where programs of this user keep what can be made again.
fn cache() -> Option<PathBuf> {
    let folder = |name| env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let usual = if cfg!(windows) {
        folder("LOCALAPPDATA")
    } else {
        folder("HOME").map(|home| home.join(if cfg!(target_os = "macos") { "Library/Caches" } else { ".cache" }))
    };
    folder("XDG_CACHE_HOME").or(usual)
}

/// Without a home there is only the folder for temporary files, and that is safe as long as nobody has put
/// anything above it that cargo would read.
fn guarded_temporary_folder() -> Result<PathBuf> {
    let folder = env::temp_dir();
    let read_by_cargo = |above: &Path| [".cargo/config.toml", ".cargo/config", "Cargo.toml"].map(|name| above.join(name));
    match folder.ancestors().flat_map(read_by_cargo).find(|file| file.exists()) {
        Some(file) => Err(Problem::new(format!(
            "there is no folder for a private copy. {} would be used by cargo, and others may have put it there.\n\
             Set XDG_CACHE_HOME to a folder of your own",
            file.display()
        ))),
        None => Ok(folder.join(NAME)),
    }
}

/// When a run was stopped in the middle, its copy is still there. A day later nobody needs it any more.
fn remove_leftovers(base: &Path) {
    let day = Duration::from_secs(24 * 60 * 60);
    for entry in fs::read_dir(base).into_iter().flatten().flatten() {
        let age = entry.metadata().and_then(|about| about.modified()).ok().and_then(|time| time.elapsed().ok());
        if age.is_some_and(|age| age > day) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn write(file: &Path, content: &[u8]) -> Result<()> {
    let failed = || format!("could not write {}", file.display());
    fs::create_dir_all(folder_of(file)).context(failed)?;
    fs::write(file, content).context(failed)
}

#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> bool {
    link.symlink_metadata().is_ok() || fs::create_dir_all(folder_of(link)).is_ok() && std::os::unix::fs::symlink(target, link).is_ok()
}

/// On Windows, links need special rights. There, what is behind them is found by name when somebody needs it.
#[cfg(not(unix))]
fn make_link(_: &Path, _: &Path) -> bool {
    false
}

pub fn manifests_below(folder: &Path) -> Vec<PathBuf> {
    files_below(folder, &|path| path.ends_with("/Cargo.toml"))
}

fn files_below(folder: &Path, wanted: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(files_below(&path, wanted));
        } else if wanted(&path.to_string_lossy().replace('\\', "/")) {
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
    path.canonicalize().map(|path| plain(&path)).context(|| format!("could not find {}", path.display()))
}

/// Windows answers with `\\?\C:\app`, which is another name for `C:\app`. Two names for one folder would not
/// be equal here.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else {
        text.strip_prefix(r"\\?\").map_or_else(|| path.to_owned(), PathBuf::from)
    }
}

fn folder_of(file: &Path) -> &Path {
    file.parent().unwrap_or(file)
}

/// The place of a real path in the copy. On Windows, `C:` becomes a folder named `C`, and a network drive
/// becomes the folders `UNC`, server and share.
fn mirrored(mirror: &Path, path: &Path) -> PathBuf {
    let mut copy = mirror.to_owned();
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => copy.push(char::from(drive).to_string()),
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => copy.extend([OsStr::new("UNC"), server, share]),
                Prefix::Verbatim(name) | Prefix::DeviceNS(name) => copy.push(name),
            },
            Component::Normal(name) => copy.push(name),
            Component::RootDir | Component::CurDir | Component::ParentDir => {}
        }
    }
    copy
}

/// The way back from the copy to the real path.
fn original(mirror: &Path, copy: &Path) -> PathBuf {
    let inside = copy.strip_prefix(mirror).unwrap_or(copy);
    if !cfg!(windows) {
        return Path::new("/").join(inside);
    }
    let mut parts = inside.components();
    let mut next = || parts.next().map(|part| part.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    let start = match next().as_str() {
        "UNC" => format!(r"\\{}\{}\", next(), next()),
        drive => format!(r"{drive}:\"),
    };
    PathBuf::from(start).join(parts.as_path())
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
        let whole =
            ["Cargo.toml", "crates/a/Cargo.toml", "Cargo.lock", ".cargo/config.toml", ".cargo/more.toml", "vendor/a/.cargo-checksum.json"];
        let empty = ["src/lib.rs", "a/build.rs", "src/bin/tool.rs", "examples/show/main.rs", "tests/all.rs"];
        let nothing = ["src/secret.rs", "README.md", "config.toml", ".env", "src/config", ".cargo/credentials.toml", ".cargo/credentials"];
        assert!(whole.iter().all(|path| matches!(keep(path), Keep::Whole)));
        assert!(empty.iter().all(|path| matches!(keep(path), Keep::Empty)));
        assert!(nothing.iter().all(|path| matches!(keep(path), Keep::Nothing)));
    }

    #[cfg(windows)]
    #[test]
    fn finds_the_way_into_the_copy_and_back() {
        let mirror = Path::new(r"C:\copy");
        for (real, copy) in [(r"D:\code\app", r"C:\copy\D\code\app"), (r"\\server\share\app", r"C:\copy\UNC\server\share\app")] {
            assert_eq!(mirrored(mirror, Path::new(real)), Path::new(copy));
            assert_eq!(original(mirror, Path::new(copy)), Path::new(real));
        }
        assert_eq!(plain(Path::new(r"\\?\D:\code")), Path::new(r"D:\code"));
        assert_eq!(plain(Path::new(r"\\?\UNC\server\share\app")), Path::new(r"\\server\share\app"));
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
