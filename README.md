# cargo creep

**See which features crept in after an update, and which crate let them in.**

`cargo update` tells you about new versions. It does not tell you that one of them switched on features in another crate, brought in new crates, or added code that runs on your computer while you build. This is a real update of [mdBook](https://github.com/rust-lang/mdBook/pull/3257), where a single crate got a new version:

```text
$ cargo creep --from be29d318^ --to be29d318

3 features and 26 new crates crept in. 1 crate was updated.

opener 0.8.5 → 0.9.0 let in
  syn 3.0.3                  + extra-traits, fold, visit
  displaydoc 0.2.7           + new crate, runs inside the compiler (proc macro)
  icu_normalizer_data 2.4.0  + new crate, runs a build script
  icu_properties_data 2.4.0  + new crate, runs a build script
  zerovec-derive 0.11.7      + new crate, runs inside the compiler (proc macro)
  yoke-derive 0.8.4          + new crate, runs inside the compiler (proc macro)
  zerofrom-derive 0.1.8      + new crate, runs inside the compiler (proc macro)
  + 20 more new crates: url 2.5.8, idna 1.1.0, idna_adapter 1.2.2, icu_normalizer 2.4.0, …
  The way back: only over Cargo.toml, because your own mdbook asks for the new version

New licence in your build: Unicode-3.0, with icu_normalizer 2.4.0, icu_properties 2.4.0 and 16 more
```

Often that is fine. You just want to know before you merge it.

## Install

```sh
cargo install --git https://github.com/Mabdelbaky1-lab/cargo-creep
```

It has no dependencies, so this takes a few seconds and lets nothing else in. Ready programs for Linux, macOS and Windows are on the [release page](https://github.com/Mabdelbaky1-lab/cargo-creep/releases/latest).

## Use

```sh
cargo creep                      # your files against the last commit
cargo creep preview              # what `cargo update` would let in, before you run it
cargo creep preview serde        # the same for one crate
cargo creep --from v1.2.0        # against a tag, a branch or a commit
```

`--paths` shows the whole way from your project to every feature. `--tests` includes what only your tests use. `--target all` looks at all platforms. `cargo creep --help` has the rest.

**Your files are never changed.** Cargo works in a copy that holds only the manifests, the lock file and cargo's settings.

### The way back

When an update let something in that you don't want, the last line of its group tells you how to undo it. This is an automatic update of [bat](https://github.com/sharkdp/bat/pull/3715):

```text
flate2 1.1.2 → 1.1.9 let in
  miniz_oxide 0.8.9   + simd  and through that simd-adler32
  simd-adler32 0.3.9  + new crate
  The way back: cargo update flate2 --precise 1.1.2  (tried on a copy: takes all of it away)
```

The command is tried before it is printed. When several crates have to go back together, it finds the order. When your own Cargo.toml needs the new version, it says so.

### In pull requests

This writes a table into the summary of the run, also for Dependabot and Renovate:

```yaml
on: pull_request
permissions:
  contents: read
jobs:
  creep:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
        with:
          fetch-depth: 2
      - uses: Mabdelbaky1-lab/cargo-creep@v0.1.0
        with:
          args: --deny build-scripts
```

`--deny` ends with an error when something of that kind crept in: `features`, `crates`, `build-scripts` or `all`. What your own Cargo.toml asks for does not count. Leave it out to see the table only.

### For coding agents

Put this into the file with instructions for your agent:

```text
Before you run `cargo update` or change a version in Cargo.toml, run `cargo creep preview --json`.
After it, run `cargo creep --json`. If `crept_in` or `new_build_scripts` is not empty, tell me what crept
in and which crate let it in, and ask me before you go on.
```

[What the JSON holds](docs/JSON.md)

## How it works

1. It copies the manifests and lock files of both states into a private temporary folder.
2. It asks `cargo tree` which packages and features each state really uses. That is the same decision that a build makes, so nothing is worked out a second time.
3. For everything new it walks up the graph until it reaches something that was there before. The crate at that point let it in. When that crate only took a big step because another one asked for it, the other one gets the blame.
4. It goes back on the copy, looks again, and tells you what that takes away.

## How well it works

Tried on the newest 40 commits that changed Cargo.lock in each of 12 projects, on 26 December 2026. An update is a commit in which at least one crate from outside got another version.

| Project | Updates | Features crept in | New code that runs while building | Errors | Median time |
| --- | ---: | ---: | ---: | ---: | ---: |
| ajeetdsouza/zoxide | 24 | 7 | 3 | 0 | 0.6 s |
| astral-sh/uv | 24 | 0 | 1 | 0 | 1.6 s |
| BurntSushi/ripgrep | 5 | 0 | 2 | 0 | 0.7 s |
| casey/just | 22 | 6 | 3 | 0 | 0.8 s |
| dandavison/delta | 25 | 4 | 3 | 0 | 1.7 s |
| helix-editor/helix | 22 | 1 | 1 | 0 | 0.9 s |
| nushell/nushell | 24 | 0 | 1 | 0 | 3.6 s |
| rust-lang/cargo | 8 | 3 | 1 | 0 | 1.7 s |
| rust-lang/mdBook | 27 | 4 | 3 | 0 | 1.2 s |
| sharkdp/bat | 35 | 7 | 4 | 0 | 1.0 s |
| sharkdp/fd | 33 | 0 | 0 | 0 | 0.5 s |
| starship/starship | 32 | 2 | 2 | 0 | 1.4 s |
| **All** | **281** | **34** | **24** | **0** | |

- **Compared with real builds:** for 7 of these updates, `cargo check` ran on both sides. The features of 1,377 crates were the same as in the output of cargo creep, without one difference.
- **The blame:** in 103 commits no Cargo.toml had changed, and it never said "your own". When a single crate was updated and something crept in, it always named that crate.
- **The way back** took away everything in its group all 37 times that one was offered. In 52 cases it said which crate needs the new version instead, and 3 times it found neither.
- **The preview** ran on the newest state of all 12 projects, with up to 310 updates at once. It took between half a second and 20 seconds, and every file stayed as it was.
- It has 75 tests of its own, with made-up crates in a small registry on the disk. They pass on Linux, macOS and Windows.

You can [repeat this](.github/workflows/real.yml) or [read the script](tests/real/updates.py).

## What it does not see

- When a crate is built twice, for your computer and for the target, a feature counts as on if it is on in one of them.
- It needs a Cargo.lock in both commits. `preview` only needs the one that you have now.
- With `resolver = "1"`, tests and other platforms can switch on features for everybody. It names the crate behind that when cargo has it at hand, and otherwise says that it came from outside the build.
- Whether a feature is good or bad. It only makes sure that you hear about it.

## Other tools

- `cargo tree -e features -i <crate>` explains one state in full detail. It is the right tool once you know where to look.
- `cargo update --dry-run`, [cargo-lockdiff](https://github.com/davidrjonas/cargo-lockdiff) and [cargo-resolvediff](https://github.com/GiGainfosystems/cargo-resolvediff) show what changes in versions. The last one also says why a crate was added and whether it has a build script, and it can do the updates in reviewable steps. None of them shows features.
- [cargo-feature-diff](https://github.com/erossx/cargo-feature-diff) compares the features in two build logs.

The idea came from a comment on r/rust: updates show new versions, but nobody says which features came with them. If you miss something, [open an issue](https://github.com/Mabdelbaky1-lab/cargo-creep/issues).

AI tools helped in the process. The tests in this repository check the result.

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), as you like.
