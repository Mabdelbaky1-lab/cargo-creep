//! Who let it in? Worlds in which the first guess would be wrong.

mod shelf;

use shelf::{has, has_not, publish_user, publish_with, Crate, Need, World, NEED};

const NOTHING_OF_YOURS: &str = "Your own";

#[test]
fn what_your_own_features_hand_on_is_not_yours() {
    let world = World::new("handed-on");
    publish_with(&world, "pool", "1.0.0", &[("std", &[]), ("extra", &[])]);
    world.app(
        "[features]\ndefault = [\"std\"]\nstd = [\"pool/std\"]\n[dependencies]\npool = { version = \"1\", default-features = false }\n",
    );
    world.commit();
    publish_with(&world, "pool", "1.0.1", &[("std", &["extra"]), ("extra", &[])]);
    world.cargo(&["update"]);
    let told = world.told(&["--paths"]);
    has(&told, &["1 feature crept in", "pool 1.0.0 → 1.0.1 let in", "pool 1.0.1  + extra", "pool/std → pool/extra"]);
    has_not(&told, &[NOTHING_OF_YOURS]);
    assert_eq!(world.creep(&["--deny", "features"]).status.code(), Some(1));
}

#[test]
fn features_from_the_command_line_are_followed_too() {
    let world = World::new("all-features");
    publish_with(&world, "pool", "1.0.0", &[("std", &[]), ("extra", &[])]);
    world.app("[features]\nstd = [\"pool/std\"]\n[dependencies]\npool = \"1\"\n");
    world.commit();
    publish_with(&world, "pool", "1.0.1", &[("std", &["extra"]), ("extra", &[])]);
    world.cargo(&["update"]);
    has(&world.told(&["--all-features"]), &["pool 1.0.0 → 1.0.1 let in", "pool 1.0.1  + extra"]);
}

#[test]
fn a_feature_that_leads_over_a_kit_is_blamed_on_the_kit() {
    let world = World::new("over-a-kit");
    publish_with(&world, "pool", "1.0.0", &[("full", &[])]);
    let needs = [Need { name: "pool", ..NEED }];
    world.publish("kit", "1.0.0", &Crate { features: &[("tls", &[])], needs: &needs, ..Crate::default() });
    world.app("[features]\ndefault = [\"tls\"]\ntls = [\"kit/tls\"]\n[dependencies]\nkit = \"1\"\n");
    world.commit();
    world.publish("kit", "1.0.1", &Crate { features: &[("tls", &["pool/full"])], needs: &needs, ..Crate::default() });
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(&told, &["kit 1.0.0 → 1.0.1 let in", "pool 1.0.0  + full"]);
    has_not(&told, &[NOTHING_OF_YOURS]);
}

#[test]
fn a_feature_that_you_switch_on_yourself_is_yours() {
    let world = World::new("own-table");
    publish_with(&world, "pool", "1.0.0", &[("full", &[])]);
    world.app("[features]\ndefault = []\nfull = [\"pool/full\"]\n[dependencies]\npool = \"1\"\n");
    world.commit();
    world.app("[features]\ndefault = [\"full\"]\nfull = [\"pool/full\"]\n[dependencies]\npool = \"1\"\n");
    has(&world.told(&["--deny", "all"]), &["Nothing crept in", "Your own app asks for", "pool 1.0.0  + full"]);
}

/// A virtual workspace without `resolver` still gets the first one.
fn old_workspace(name: &str, rest: &str) -> World {
    let world = World::new(name);
    world.write("work/app/Cargo.toml", "[workspace]\nmembers = [\"one\"]\n");
    world.write("work/app/.gitignore", "/target\n");
    world.write("work/app/one/Cargo.toml", &format!("[package]\nname = \"one\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{rest}"));
    world.write("work/app/one/src/lib.rs", "");
    world
}

#[test]
fn with_the_old_resolver_a_crate_for_tests_can_be_the_one() {
    let world = old_workspace("old-tests", "[dependencies]\npool = \"1\"\n[dev-dependencies]\nbench = \"1\"\n");
    publish_with(&world, "pool", "1.0.0", &[("mock", &[])]);
    publish_user(&world, "bench", "1.0.0", "pool", "1", &[]);
    world.commit();
    publish_user(&world, "bench", "1.0.1", "pool", "1", &["mock"]);
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(&told, &["1 feature crept in", "bench 1.0.0 → 1.0.1 let in", "pool 1.0.0  + mock"]);
    has_not(&told, &[NOTHING_OF_YOURS, "new crate"]);
}

#[test]
fn with_the_old_resolver_another_platform_can_be_the_one() {
    let world = World::new("old-platform");
    publish_with(&world, "pool", "1.0.0", &[("win", &[])]);
    let needs = |features| [Need { name: "pool", ..NEED }, Need { name: "pool", features, target: "cfg(target_os = \"haiku\")", ..NEED }];
    world.publish("kit", "1.0.0", &Crate { needs: &needs(&[]), ..Crate::default() });
    world.app("resolver = \"1\"\n[dependencies]\nkit = \"1\"\n");
    world.commit();
    world.publish("kit", "1.0.1", &Crate { needs: &needs(&["win"]), ..Crate::default() });
    world.cargo(&["update"]);
    has(&world.told(&[]), &["kit 1.0.0 → 1.0.1 let in", "pool 1.0.0  + win"]);
}

/// `middle` can use `engine`, and only `top` ever asks for that.
fn middle_can_use_engine(name: &str) -> World {
    let world = World::new(name);
    world.publish("engine", "1.0.0", &Crate { build_script: true, ..Crate::default() });
    publish_middle(&world, "1.0.0");
    publish_user(&world, "top", "1.0.0", "middle", "1", &[]);
    world
}

fn publish_middle(world: &World, version: &str) {
    let needs = [Need { name: "engine", optional: true, ..NEED }];
    world.publish("middle", version, &Crate { features: &[("fast", &["dep:engine"])], needs: &needs, ..Crate::default() });
}

#[test]
fn who_switches_on_an_optional_crate_is_blamed_even_when_its_owner_changed_too() {
    let world = middle_can_use_engine("owner-changed");
    world.app("[dependencies]\ntop = \"1\"\n");
    world.commit();
    publish_middle(&world, "1.0.1");
    publish_user(&world, "top", "1.0.1", "middle", "1", &["fast"]);
    world.cargo(&["update"]);
    let told = world.told(&["--paths"]);
    has(
        &told,
        &[
            "top 1.0.0 → 1.0.1 let in",
            "top 1.0.1 → middle/fast → engine/default → engine 1.0.0",
            "Updated without letting anything in: middle",
        ],
    );
    has_not(&told, &["middle 1.0.0 → 1.0.1 let in", "also wanted by"]);
}

#[test]
fn what_you_open_yourself_is_yours_even_when_its_owner_changed_too() {
    let world = middle_can_use_engine("opened-by-you");
    world.app("[dependencies]\ntop = \"1\"\nmiddle = \"1\"\n");
    world.commit();
    publish_middle(&world, "1.0.1");
    world.app("[dependencies]\ntop = \"1\"\nmiddle = { version = \"1\", features = [\"fast\"] }\n");
    world.cargo(&["update"]);
    has(&world.told(&["--deny", "all"]), &["Nothing crept in", "Your own app asks for", "engine 1.0.0  + new crate"]);
}

#[test]
fn a_patched_crate_of_your_own_is_not_to_blame_when_somebody_else_opens_it() {
    let world = middle_can_use_engine("patched");
    world.write(
        "work/app/middle/Cargo.toml",
        "[package]\nname = \"middle\"\nversion = \"1.0.0\"\nedition = \"2021\"\n[features]\nfast = [\"dep:engine\"]\n[dependencies]\nengine = { version = \"1\", optional = true }\n",
    );
    world.write("work/app/middle/src/lib.rs", "");
    world.app("[dependencies]\ntop = \"1\"\n[patch.crates-io]\nmiddle = { path = \"middle\" }\n");
    world.commit();
    publish_user(&world, "top", "1.0.1", "middle", "1", &["fast"]);
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(&told, &["top 1.0.0 → 1.0.1 let in", "engine 1.0.0  + new crate"]);
    has_not(&told, &[NOTHING_OF_YOURS]);
}

#[test]
fn an_unrelated_new_feature_is_not_blamed_for_another_version() {
    let world = World::new("unrelated");
    publish_with(&world, "pool", "1.0.0", &[]);
    let needs = [Need { name: "pool", version: ">=1, <3", ..NEED }];
    world.publish("middle", "1.0.0", &Crate { features: &[("pretty", &[])], needs: &needs, ..Crate::default() });
    publish_user(&world, "top", "1.0.0", "middle", "1", &[]);
    world.app("[dependencies]\ntop = \"1\"\npool = \"1\"\n");
    world.commit();
    publish_with(&world, "pool", "2.0.0", &[]);
    publish_user(&world, "top", "1.0.1", "middle", "1", &["pretty"]);
    world.cargo(&["update"]);
    world.cargo(&["update", "pool@1.0.0"]);
    let told = world.told(&["--paths"]);
    has(&told, &["top 1.0.0 → 1.0.1 let in", "middle 1.0.0  + pretty"]);
    has_not(&told, &["middle/pretty → pool"]);
}

#[test]
fn an_app_that_uses_two_versions_is_not_blamed_for_the_wrong_one() {
    let world = World::new("both-versions");
    let features: &[(&str, &[&str])] = &[("default", &[]), ("full", &[])];
    publish_with(&world, "pool", "1.0.0", features);
    publish_with(&world, "pool", "2.0.0", features);
    publish_user(&world, "aaa", "1.0.0", "pool", "1", &[]);
    publish_user(&world, "bbb", "1.0.0", "pool", "2", &["full"]);
    world.app(
        "[dependencies]\naaa = \"1\"\nbbb = \"1\"\npool1 = { package = \"pool\", version = \"1\" }\n\
         pool2 = { package = \"pool\", version = \"2\", features = [\"full\"] }\n",
    );
    world.commit();
    publish_user(&world, "aaa", "1.0.1", "pool", "1", &["full"]);
    world.cargo(&["update"]);
    let told = world.told(&["--paths"]);
    has(&told, &["aaa 1.0.0 → 1.0.1 let in", "pool 1.0.0  + full"]);
    has_not(&told, &[NOTHING_OF_YOURS, "pool 2.0.0"]);
}

#[test]
fn a_version_that_goes_down_can_let_something_in_too() {
    let world = World::new("down");
    publish_with(&world, "pool", "1.0.0", &[("default", &["std"]), ("std", &[])]);
    publish_with(&world, "pool", "1.1.0", &[("default", &[]), ("std", &[])]);
    world.app("[dependencies]\npool = \"1\"\n");
    world.commit();
    world.cargo(&["update", "pool", "--precise", "1.0.0"]);
    has(&world.told(&[]), &["pool 1.1.0 → 1.0.0 let in", "pool 1.0.0  + std"]);
}

#[test]
fn your_own_version_and_build_script_do_not_count() {
    let world = World::new("own-script");
    publish_with(&world, "pool", "1.0.0", &[]);
    world.app("[dependencies]\npool = \"1\"\n");
    world.commit();
    world
        .write("work/app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.2.0\"\nedition = \"2021\"\n[dependencies]\npool = \"1\"\n");
    world.write("work/app/build.rs", "fn main() {}\n");
    let told = world.told(&["--deny", "all"]);
    has(&told, &["Nothing crept in. The build uses the same crates and features as before."]);
    has_not(&told, &["now runs a build script"]);
}

#[test]
fn new_packages_of_your_own_that_need_each_other_are_not_lost() {
    let world = World::new("cycle");
    world.publish("engine", "1.0.0", &Crate { build_script: true, ..Crate::default() });
    world.write("work/app/Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"one\"]\n");
    world.write("work/app/.gitignore", "/target\n");
    let package = |name: &str, rest: &str| {
        world.write(
            &format!("work/app/{name}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{rest}"),
        );
        world.write(&format!("work/app/{name}/src/lib.rs"), "");
    };
    package("one", "");
    world.commit();
    world.write("work/app/Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"one\", \"core\", \"helper\"]\n");
    package("core", "[dependencies]\nengine = \"1\"\n[dev-dependencies]\nhelper = { path = \"../helper\" }\n");
    package("helper", "[dependencies]\ncore = { path = \"../core\" }\n");
    for args in [&[][..], &["--tests"]] {
        has(&world.told(args), &["Your own core asks for", "engine 1.0.0", "core 0.1.0", "helper 0.1.0"]);
    }
}

/// Another registry than crates.io, filled from the same shelf.
fn add_registry(world: &World) {
    let settings = shelf::content(&world.path(".cargo/config.toml"));
    let mine = "[registries.mine]\nindex = \"sparse+https://example.invalid/index/\"\n[source.mine]\n\
                registry = \"sparse+https://example.invalid/index/\"\nreplace-with = \"shelf\"\n";
    world.write(".cargo/config.toml", &format!("{settings}{mine}"));
}

#[test]
fn a_proc_macro_from_another_registry_is_not_yours() {
    let world = World::new("registry");
    add_registry(&world);
    world.publish("engine", "1.0.0", &Crate { build_script: true, ..Crate::default() });
    world.publish("spell", "1.0.0", &Crate { proc_macro: true, ..Crate::default() });
    world.app("[dependencies]\nspell = { version = \"1\", registry = \"mine\" }\n");
    world.commit();
    let needs = [Need { name: "engine", ..NEED }];
    world.publish("spell", "1.0.1", &Crate { proc_macro: true, needs: &needs, ..Crate::default() });
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(&told, &["1 new crate crept in", "spell 1.0.0 → 1.0.1 let in", "engine 1.0.0  + new crate, runs a build script"]);
    has_not(&told, &[NOTHING_OF_YOURS]);
}

#[test]
fn a_proc_macro_from_git_is_seen() {
    let world = World::new("git-macro");
    let source = |name: &str| {
        format!("[source.\"git+https://example.invalid/{name}\"]\ngit = \"https://example.invalid/{name}\"\nreplace-with = \"vendored\"\n")
    };
    world.write("work/app/.cargo/config.toml", &format!("{}{}[source.vendored]\ndirectory = \"vendor\"\n", source("kit"), source("spell")));
    let vendor = |name: &str, version: &str, rest: &str| {
        let manifest = format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\nlicense = \"MIT\"\n{rest}");
        world.write(&format!("work/app/vendor/{name}/Cargo.toml"), &manifest);
        world.write(&format!("work/app/vendor/{name}/src/lib.rs"), "");
        world.write(&format!("work/app/vendor/{name}/.cargo-checksum.json"), "{\"files\":{}}");
    };
    let lock = |version: &str, commit: &str, spell: bool| {
        let commit = commit.repeat(40);
        let app = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"kit\",\n]\n";
        let kit =
            format!("\n[[package]]\nname = \"kit\"\nversion = \"{version}\"\nsource = \"git+https://example.invalid/kit#{commit}\"\n");
        let more = format!("dependencies = [\n \"spell\",\n]\n\n[[package]]\nname = \"spell\"\nversion = \"0.1.0\"\nsource = \"git+https://example.invalid/spell#{commit}\"\n");
        world.write("work/app/Cargo.lock", &format!("{app}{kit}{}", if spell { more.as_str() } else { "" }));
    };
    world.app("[dependencies]\nkit = { git = \"https://example.invalid/kit\" }\n");
    vendor("kit", "0.1.0", "");
    lock("0.1.0", "a", false);
    world.git(&["init", "-q"]);
    world.git(&["add", "-A"]);
    world.git(&["commit", "-q", "-m", "State"]);
    vendor("kit", "0.1.1", "[dependencies]\nspell = { git = \"https://example.invalid/spell\" }\n");
    vendor("spell", "0.1.0", "[lib]\nproc-macro = true\n");
    lock("0.1.1", "b", true);
    has(&world.told(&[]), &["kit 0.1.0 (aaaaaaaa) → 0.1.1 (bbbbbbbb) let in", "+ new crate, runs inside the compiler (proc macro)"]);
    assert_eq!(world.creep(&["--deny", "build-scripts"]).status.code(), Some(1));
}
