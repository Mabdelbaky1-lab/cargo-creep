//! A small world for the tests: a project in a git repository, and a registry on the disk with invented
//! crates in place of crates.io. Nothing here touches the network or the cargo folder of the user.
#![allow(clippy::pedantic, dead_code)]

mod sha256;

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// An invented crate. Everything is optional.
#[derive(Default)]
pub struct Crate<'a> {
    pub features: &'a [(&'a str, &'a [&'a str])],
    pub needs: &'a [Need<'a>],
    pub build_script: bool,
    pub licence: &'a str,
    pub proc_macro: bool,
}

/// `Need { name: "pool", version: "1", ..NEED }`
pub struct Need<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub features: &'a [&'a str],
    pub optional: bool,
    /// The name of the dependency in the manifest, when it is another one.
    pub key: &'a str,
    /// default-features = false
    pub bare: bool,
    pub target: &'a str,
    pub kind: &'a str,
}

pub const NEED: Need<'static> =
    Need { name: "", version: "1", features: &[], optional: false, key: "", bare: false, target: "", kind: "normal" };

pub struct World {
    folder: PathBuf,
}

impl World {
    pub fn new(name: &str) -> Self {
        let folder = env::temp_dir().join(format!("cargo-creep-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let world = Self { folder };
        fs::create_dir_all(world.path("shelf/index")).unwrap();
        // Settings above the project count for cargo too, so this is also a test that they are found.
        let shelf = world.path("shelf").display().to_string().replace('\\', "/");
        world.write(
            ".cargo/config.toml",
            &format!("[source.crates-io]\nreplace-with = \"shelf\"\n[source.shelf]\nlocal-registry = \"{shelf}\"\n"),
        );
        world
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    pub fn write(&self, path: &str, content: &str) {
        let file = self.folder.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    /// Puts a crate into the registry, as crates.io would hold it: the packed source and a line in the index.
    pub fn publish(&self, name: &str, version: &str, about: &Crate) {
        let (folder, features) = (format!("{name}-{version}"), pairs(about.features));
        let mut manifest = format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n");
        manifest += if about.build_script { "build = \"build.rs\"\n" } else { "build = false\n" };
        manifest += &format!("license = \"{}\"\n[features]\n", if about.licence.is_empty() { "MIT" } else { about.licence });
        for (feature, list) in &features {
            manifest += &format!("{feature} = {list}\n");
        }
        let mut needs = Vec::new();
        for need in about.needs {
            let (name, req, features, optional) = (need.name, need.version, strings(need.features), need.optional);
            let key = if need.key.is_empty() { name } else { need.key };
            let table = match need.kind {
                "build" => "build-dependencies",
                _ => "dependencies",
            };
            let table = if need.target.is_empty() { table.to_owned() } else { format!("target.'{}'.{table}", need.target) };
            manifest += &format!(
                "[{table}.{key}]\npackage = \"{name}\"\nversion = \"{req}\"\nfeatures = {features}\noptional = {optional}\ndefault-features = {}\n",
                !need.bare
            );
            let target = if need.target.is_empty() { "null".to_owned() } else { format!("{:?}", need.target) };
            let package = if need.key.is_empty() { String::new() } else { format!(r#""package":"{name}","#) };
            let req = if req.starts_with(|c: char| c.is_ascii_digit()) { format!("^{req}") } else { req.to_owned() };
            needs.push(format!(
                r#"{{"name":"{key}",{package}"req":"{req}","features":{features},"optional":{optional},"default_features":{},"target":{target},"kind":"{}"}}"#,
                !need.bare, need.kind
            ));
        }
        if about.proc_macro {
            manifest += "[lib]\nproc-macro = true\n";
        }
        self.write(&format!("stock/{folder}/Cargo.toml"), &manifest);
        self.write(&format!("stock/{folder}/src/lib.rs"), "");
        if about.build_script {
            self.write(&format!("stock/{folder}/build.rs"), "fn main() {}\n");
        }

        let packed = self.path(&format!("shelf/{folder}.crate"));
        // Without this, tar on a Mac packs a hidden file beside every file, and cargo refuses those.
        let mut tar = Command::new("tar");
        let done =
            tar.env("COPYFILE_DISABLE", "1").arg("-czf").arg(&packed).arg("-C").arg(self.path("stock")).arg(&folder).status().unwrap();
        assert!(done.success());
        let features: Vec<String> = features.iter().map(|(name, list)| format!("\"{name}\":{list}")).collect();
        let line = format!(
            r#"{{"name":"{name}","vers":"{version}","deps":[{}],"cksum":"{}","features":{{}},"features2":{{{}}},"yanked":false,"v":2}}"#,
            needs.join(","),
            sha256::hex(&fs::read(&packed).unwrap()),
            features.join(",")
        );
        let index = self.path("shelf/index").join(match name.len() {
            short @ 1..=2 => format!("{short}/{name}"),
            3 => format!("3/{}/{name}", &name[..1]),
            _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
        });
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        let mut index = fs::OpenOptions::new().create(true).append(true).open(index).unwrap();
        writeln!(index, "{line}").unwrap();
    }

    /// The project: one package with these dependencies.
    pub fn app(&self, rest: &str) {
        self.write("work/app/Cargo.toml", &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{rest}"));
        self.write("work/app/src/main.rs", "fn main() {}\n");
        self.write("work/app/.gitignore", "/target\n");
    }

    pub fn cargo(&self, args: &[&str]) {
        let output = self.command(env!("CARGO")).args(args).arg("--offline").output().unwrap();
        assert!(output.status.success(), "cargo {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    pub fn git(&self, args: &[&str]) {
        let output = self.command("git").args(["-c", "user.name=Test", "-c", "user.email=test@example.com"]).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    /// Makes a commit of everything, with the newest versions from the shelf in Cargo.lock.
    pub fn commit(&self) {
        if !self.path("work/app/.git").exists() {
            self.git(&["init", "-q"]);
        }
        self.cargo(&["update"]);
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "State"]);
    }

    pub fn creep(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_cargo-creep"))
            .env("CARGO", env!("CARGO"))
            .args(["creep", "--offline"])
            .args(args)
            .output()
            .unwrap()
    }

    /// What it printed. It must have worked.
    pub fn told(&self, args: &[&str]) -> String {
        let output = self.creep(args);
        let (out, err) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(output.status.success(), "cargo creep {args:?}: {out}{err}");
        out.into_owned()
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.path("work/app"))
            .env("CARGO_HOME", self.path("cargo-home"))
            .env("XDG_CACHE_HOME", self.path("cache"))
            .env_remove("CARGO_TARGET_DIR");
        command
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // To look around in it: KEEP_WORLDS=1 cargo test names_the_crate
        if env::var_os("KEEP_WORLDS").is_none() {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

pub fn content(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// `["a", "b"]`, which is the same in TOML and in JSON.
fn strings(words: &[&str]) -> String {
    format!("{words:?}")
}

fn pairs(features: &[(&str, &[&str])]) -> Vec<(String, String)> {
    features.iter().map(|(name, list)| ((*name).to_owned(), strings(list))).collect()
}

/// The output holds all of these, in any order.
pub fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "`{part}` is missing in:\n{text}");
    }
}

pub fn has_not(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(!text.contains(part), "`{part}` should not be in:\n{text}");
    }
}

/// A crate with these features and nothing else.
pub fn publish_with(world: &World, name: &str, version: &str, features: &[(&str, &[&str])]) {
    world.publish(name, version, &Crate { features, ..Crate::default() });
}

/// A crate that only needs another one, with these features.
pub fn publish_user(world: &World, name: &str, version: &str, needs: &str, needed: &str, features: &[&str]) {
    let needs = [Need { name: needs, version: needed, features, ..NEED }];
    world.publish(name, version, &Crate { needs: &needs, ..Crate::default() });
}
