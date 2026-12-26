//! The whole way: a real project, real cargo, real git, and crates that were made up for each question.

mod shelf;

use shelf::{content, Crate, Need, World, NEED};

/// An app that uses net-kit, which uses tide-pool with one small feature. The next net-kit wants all of it.
fn net_kit_wants_more(name: &str) -> World {
    let world = World::new(name);
    world.publish("signal-box", "0.2.0", &Crate { build_script: true, ..Crate::default() });
    let pool = Crate {
        features: &[("net", &[]), ("fs", &[]), ("process", &["dep:signal-box"]), ("full", &["net", "fs", "process"])],
        needs: &[Need { name: "signal-box", version: "0.2", optional: true, ..NEED }],
        ..Crate::default()
    };
    world.publish("tide-pool", "1.4.0", &pool);
    world.publish("paint", "1.0.4", &Crate::default());
    let needs_pool = |feature| [Need { name: "tide-pool", features: feature, ..NEED }];
    world.publish("net-kit", "0.3.1", &Crate { needs: &needs_pool(&["net"]), ..Crate::default() });
    world.app("[dependencies]\nnet-kit = \"0.3\"\npaint = \"1\"\n");
    world.commit();
    world.publish("paint", "1.0.5", &Crate::default());
    world.publish("net-kit", "0.3.2", &Crate { needs: &needs_pool(&["full"]), ..Crate::default() });
    world
}

/// A crate that only needs another one, with these features.
fn publish_user(world: &World, name: &str, version: &str, needs: &str, needed: &str, features: &[&str]) {
    let needs = [Need { name: needs, version: needed, features, ..NEED }];
    world.publish(name, version, &Crate { needs: &needs, ..Crate::default() });
}

fn publish_with(world: &World, name: &str, version: &str, features: &[(&str, &[&str])]) {
    world.publish(name, version, &Crate { features, ..Crate::default() });
}

fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "`{part}` is missing in:\n{text}");
    }
}

fn has_not(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(!text.contains(part), "`{part}` should not be in:\n{text}");
    }
}

#[test]
fn names_the_crate_that_let_a_feature_in() {
    let world = net_kit_wants_more("names");
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(
        &told,
        &[
            "3 features and 1 new crate crept in. 2 crates were updated.",
            "net-kit 0.3.1 → 0.3.2 let in",
            "tide-pool 1.4.0   + full  and through that fs and process",
            "signal-box 0.2.0  + new crate, runs a build script",
            "Updated without letting anything in: paint 1.0.4 → 1.0.5",
        ],
    );
}

#[test]
fn the_way_back_was_tried_and_works() {
    let world = net_kit_wants_more("back");
    world.cargo(&["update"]);
    has(&world.told(&[]), &["The way back: cargo update net-kit --precise 0.3.1  (tried on a copy: takes all of it away)"]);
    world.cargo(&["update", "net-kit", "--precise", "0.3.1"]);
    has(&world.told(&[]), &["Nothing crept in. 1 crate was updated."]);
}

#[test]
fn a_preview_shows_the_same_and_changes_nothing() {
    let world = net_kit_wants_more("preview");
    let lock = world.path("work/app/Cargo.lock");
    let before = content(&lock);
    let told = world.told(&["preview"]);
    has(&told, &["your files after `cargo update`", "net-kit 0.3.1 → 0.3.2 let in", "+ full"]);
    has(&world.told(&["preview", "paint"]), &["Nothing crept in. 1 crate was updated."]);
    assert_eq!(content(&lock), before);
    assert!(!world.path("work/app/target").exists());
}

#[test]
fn compares_two_commits_and_leaves_the_repository_alone() {
    let world = net_kit_wants_more("commits");
    world.commit();
    has(&world.told(&["--from", "HEAD~1", "--to", "HEAD"]), &["net-kit 0.3.1 → 0.3.2 let in"]);
    has(&world.told(&["--from", "HEAD"]), &["Nothing crept in. The build uses the same crates and features as before."]);
    let index = world.path("work/app/.git/index");
    let before = std::fs::read(&index).unwrap();
    world.told(&["--from", "HEAD~1"]);
    assert_eq!(std::fs::read(&index).unwrap(), before);
}

#[test]
fn what_you_ask_for_yourself_did_not_creep_in() {
    let world = net_kit_wants_more("yours");
    world.app("[dependencies]\nnet-kit = \"0.3\"\npaint = \"1\"\ntide-pool = { version = \"1\", features = [\"fs\"] }\n");
    world.cargo(&["update", "net-kit", "--precise", "0.3.1"]);
    let told = world.told(&["--deny", "all"]);
    has(&told, &["Nothing crept in", "Your own app asks for", "tide-pool 1.4.0  + fs"]);
}

#[test]
fn an_edited_manifest_counts_before_the_next_build() {
    let world = net_kit_wants_more("edited");
    let lock = world.path("work/app/Cargo.lock");
    let before = content(&lock);
    world.app("[dependencies]\nnet-kit = \"0.3\"\npaint = \"1\"\nsignal-box = \"0.2\"\n");
    let told = world.told(&[]);
    has(&told, &["Your own app asks for", "signal-box 0.2.0  + new crate, runs a build script"]);
    has(&told, &["Cargo.lock did not fit Cargo.toml in your files, so cargo completed it, here in the copy"]);
    assert_eq!(content(&lock), before);
}

#[test]
fn a_crate_can_let_features_into_itself() {
    let world = World::new("itself");
    publish_with(&world, "paint", "1.0.0", &[("default", &["std"]), ("std", &[]), ("color", &[])]);
    world.app("[dependencies]\npaint = \"1\"\n");
    world.commit();
    publish_with(&world, "paint", "1.1.0", &[("default", &["std", "color"]), ("std", &[]), ("color", &[])]);
    world.cargo(&["update"]);
    has(&world.told(&["--paths"]), &["paint 1.0.0 → 1.1.0 let in", "paint 1.1.0  + color", "paint/default → paint/color"]);
}

#[test]
fn follows_the_chain_to_the_crate_that_really_changed() {
    let world = World::new("chain");
    publish_with(&world, "deep", "1.0.0", &[("extra", &[])]);
    let needs = [Need { name: "deep", ..NEED }];
    world.publish("middle", "1.0.0", &Crate { features: &[("more", &["deep/extra"])], needs: &needs, ..Crate::default() });
    publish_user(&world, "top", "1.0.0", "middle", "1", &[]);
    world.app("[dependencies]\ntop = \"1\"\n");
    world.commit();
    publish_user(&world, "top", "1.0.1", "middle", "1", &["more"]);
    world.cargo(&["update"]);
    let told = world.told(&["--paths"]);
    has(&told, &["top 1.0.0 → 1.0.1 let in", "deep 1.0.0    + extra", "middle 1.0.0  + more", "top 1.0.1 → middle/more → deep/extra"]);
    has_not(&told, &["middle 1.0.0, the same as before"]);
}

#[test]
fn an_optional_dependency_is_blamed_on_who_opened_it() {
    let world = World::new("optional");
    world.publish("engine", "1.0.0", &Crate::default());
    let needs = [Need { name: "engine", optional: true, ..NEED }];
    world.publish("middle", "1.0.0", &Crate { features: &[("fast", &["dep:engine"])], needs: &needs, ..Crate::default() });
    publish_user(&world, "top", "1.0.0", "middle", "1", &[]);
    world.app("[dependencies]\ntop = \"1\"\n");
    world.commit();
    publish_user(&world, "top", "1.0.1", "middle", "1", &["fast"]);
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(&told, &["1 feature and 1 new crate crept in", "top 1.0.0 → 1.0.1 let in", "+ fast", "engine 1.0.0  + new crate"]);
}

#[test]
fn only_the_feature_that_opens_a_dependency_is_blamed_for_it() {
    let world = World::new("opened");
    world.publish("engine", "1.0.0", &Crate::default());
    let needs = [Need { name: "engine", optional: true, ..NEED }];
    let features: &[(&str, &[&str])] = &[("fast", &["dep:engine"]), ("pretty", &[]), ("all", &["fast"])];
    world.publish("middle", "1.0.0", &Crate { features, needs: &needs, ..Crate::default() });
    publish_user(&world, "racer", "1.0.0", "middle", "1", &[]);
    publish_user(&world, "painter", "1.0.0", "middle", "1", &[]);
    world.app("[dependencies]\nracer = \"1\"\npainter = \"1\"\n");
    world.commit();
    publish_user(&world, "racer", "1.0.1", "middle", "1", &["all"]);
    publish_user(&world, "painter", "1.0.1", "middle", "1", &["pretty"]);
    world.cargo(&["update"]);
    let told = world.told(&["--paths"]);
    has(
        &told,
        &[
            "racer 1.0.0 → 1.0.1 let in",
            "racer 1.0.1 → middle/all → middle/fast → engine/default → engine 1.0.0",
            "painter 1.0.0 → 1.0.1 let in",
            "cargo update racer --precise 1.0.0  (tried on a copy: takes all of it away)",
        ],
    );
    has_not(&told, &["also wanted by"]);
}

/// `table` draws with `grid`, and `grid` has one thing more on by default in its next big version.
fn table_takes_a_big_step(name: &str) -> World {
    let world = World::new(name);
    publish_with(&world, "grid", "0.1.0", &[("default", &[]), ("fast", &[])]);
    publish_user(&world, "table", "0.1.0", "grid", "0.1", &[]);
    world.app("[dependencies]\ntable = \"0.1\"\n");
    world.commit();
    publish_with(&world, "grid", "0.2.0", &[("default", &["fast"]), ("fast", &[])]);
    publish_user(&world, "table", "0.2.0", "grid", "0.2", &[]);
    world.app("[dependencies]\ntable = \"0.2\"\n");
    world.cargo(&["update"]);
    world
}

#[test]
fn a_big_step_is_blamed_on_the_crate_that_asked_for_it() {
    let world = table_takes_a_big_step("step");
    let told = world.told(&["--paths"]);
    has(&told, &["table 0.1.0 → 0.2.0 let in", "grid 0.2.0  + fast", "table 0.2.0 → grid 0.2.0 → grid/default → grid/fast"]);
    has_not(&told, &["grid 0.1.0 → 0.2.0 let in", "Updated without letting anything in"]);
}

#[test]
fn says_who_stands_in_the_way_back() {
    let world = table_takes_a_big_step("blocked");
    has(&world.told(&[]), &["The way back: only over Cargo.toml, because your own app asks for the new version"]);
    has(&world.told(&["--json"]), &["\"blocked_by\": \"app\""]);
}

#[test]
fn the_way_back_can_lead_over_another_crate() {
    let world = World::new("over");
    publish_with(&world, "inner", "1.0.0", &[("default", &[]), ("fast", &[])]);
    publish_user(&world, "outer", "1.0.0", "inner", "1", &[]);
    world.app("[dependencies]\nouter = \"1\"\n");
    world.commit();
    publish_with(&world, "inner", "1.0.1", &[("default", &["fast"]), ("fast", &[])]);
    publish_user(&world, "outer", "1.0.1", "inner", "1.0.1", &[]);
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(
        &told,
        &["inner 1.0.0 → 1.0.1 let in", "The way back: cargo update outer --precise 1.0.0 && cargo update inner --precise 1.0.0  (tried on a copy: takes all of it away)"],
    );
}

#[test]
fn two_versions_of_a_crate_are_kept_apart() {
    let world = World::new("versions");
    let features: &[(&str, &[&str])] = &[("default", &[]), ("full", &[])];
    publish_with(&world, "pool", "1.0.0", features);
    publish_with(&world, "pool", "2.0.0", features);
    publish_user(&world, "old-user", "1.0.0", "pool", "1", &[]);
    publish_user(&world, "new-user", "1.0.0", "pool", "2", &[]);
    world.app("[dependencies]\nold-user = \"1\"\nnew-user = \"1\"\n");
    world.commit();
    publish_user(&world, "old-user", "1.0.1", "pool", "1", &["full"]);
    world.cargo(&["update"]);
    let told = world.told(&[]);
    has(&told, &["old-user 1.0.0 → 1.0.1 let in", "pool 1.0.0  + full"]);
    has_not(&told, &["pool 2.0.0", "More than once"]);
}

#[test]
fn a_second_copy_of_a_crate_is_pointed_out() {
    let world = World::new("copies");
    world.publish("pool", "1.0.0", &Crate::default());
    publish_user(&world, "kit", "1.0.0", "pool", "1", &[]);
    world.app("[dependencies]\nkit = \"1\"\npool = \"1\"\n");
    world.commit();
    world.publish("pool", "2.0.0", &Crate { licence: "MPL-2.0", ..Crate::default() });
    publish_user(&world, "kit", "1.0.1", "pool", "2", &[]);
    world.cargo(&["update"]);
    has(
        &world.told(&[]),
        &[
            "kit 1.0.0 → 1.0.1 let in",
            "pool 2.0.0  + new crate",
            "New licence in your build: MPL-2.0, with pool 2.0.0",
            "More than once in your build now: pool 1.0.0 and 2.0.0",
        ],
    );
}

#[test]
fn features_that_only_tests_use_are_shown_on_request() {
    let world = World::new("tests");
    publish_with(&world, "pool", "1.0.0", &[("mock", &[])]);
    publish_user(&world, "bench", "1.0.0", "pool", "1", &[]);
    world.app("[dependencies]\npool = \"1\"\n[dev-dependencies]\nbench = \"1\"\n");
    world.commit();
    publish_user(&world, "bench", "1.0.1", "pool", "1", &["mock"]);
    world.cargo(&["update"]);
    has(&world.told(&[]), &["Nothing crept in", "Changed in Cargo.lock, but not used by this build: bench 1.0.1"]);
    has(&world.told(&["--tests"]), &["bench 1.0.0 → 1.0.1 let in", "+ mock"]);
}

#[test]
fn a_new_build_script_in_an_old_crate_is_pointed_out() {
    let world = World::new("script");
    world.publish("quiet", "1.0.0", &Crate::default());
    world.app("[dependencies]\nquiet = \"1\"\n");
    world.commit();
    world.publish("quiet", "1.0.1", &Crate { build_script: true, ..Crate::default() });
    world.cargo(&["update"]);
    has(&world.told(&[]), &["quiet 1.0.1 now runs a build script and did not before"]);
    assert_eq!(world.creep(&["--deny", "build-scripts"]).status.code(), Some(1));
}

#[test]
fn deny_ends_with_one_only_when_something_crept_in() {
    let world = net_kit_wants_more("deny");
    let code = |args: &[&str]| world.creep(args).status.code();
    assert_eq!(code(&["--deny", "all"]), Some(0));
    world.cargo(&["update"]);
    assert_eq!(code(&[]), Some(0));
    for what in ["features", "crates", "build-scripts", "all"] {
        assert_eq!(code(&["--deny", what]), Some(1), "{what}");
    }
}

#[test]
fn a_dependency_beside_the_repository_is_found() {
    let world = World::new("beside");
    publish_with(&world, "pool", "1.0.0", &[("full", &[])]);
    world.write(
        "work/shared/Cargo.toml",
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\npool = \"1\"\n",
    );
    world.write("work/shared/src/lib.rs", "");
    world.app("[dependencies]\nshared = { path = \"../shared\" }\n");
    world.commit();
    world.app("[dependencies]\nshared = { path = \"../shared\" }\npool = { version = \"1\", features = [\"full\"] }\n");
    has(&world.told(&[]), &["Your own app asks for", "+ full", "shared is not part of the commit, so both sides use it as it is today"]);
}

#[test]
fn json_and_markdown_tell_the_same() {
    let world = net_kit_wants_more("formats");
    world.cargo(&["update"]);
    let json = world.told(&["--json"]);
    has(
        &json,
        &[
            "\"format\": 1",
            "\"kind\": \"updated\"",
            "\"crate\": \"net-kit\"",
            "\"commands\": [",
            "\"cargo update net-kit --precise 0.3.1\"",
            "\"build_script\": true",
        ],
    );
    let markdown = world.told(&["--markdown"]);
    has(
        &markdown,
        &[
            "### 3 features and 1 new crate crept in",
            "| **net-kit** 0.3.1 → 0.3.2 | `tide-pool` 1.4.0: `full`<br>and through that `fs` and `process` |",
            "| | The way back: `cargo update net-kit --precise 0.3.1` | tried on a copy: takes all of it away |",
        ],
    );
}

#[test]
fn says_plainly_what_is_missing() {
    let world = World::new("missing");
    world.app("");
    let complaint = |args: &[&str]| {
        let output = world.creep(args);
        assert_eq!(output.status.code(), Some(2));
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    has(&complaint(&[]), &["not in a git repository", "cargo creep preview"]);
    world.commit();
    has(&complaint(&["--from", "v9"]), &["git does not know `v9` here"]);
    has(&complaint(&["-p", "nobody"]), &["while looking at HEAD (", "nobody"]);
    std::fs::write(world.path("work/app/.gitignore"), "/target\nCargo.lock\n").unwrap();
    world.git(&["rm", "-q", "--cached", "Cargo.lock"]);
    world.git(&["commit", "-q", "-a", "-m", "Without a lock file"]);
    has(&complaint(&[]), &["there is no Cargo.lock in", "cargo creep preview"]);
    std::fs::remove_file(world.path("work/app/Cargo.lock")).unwrap();
    has(&complaint(&["preview"]), &["there is no Cargo.lock yet"]);
}
