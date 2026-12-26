# The JSON output

`cargo creep --json` prints one object. `format` is 1. It goes up when a field changes its meaning or goes away. New fields can come at any time.

| Field | What it holds |
| --- | --- |
| `from`, `to` | What was compared, in words |
| `crept_in` | A list of groups: everything new that your own Cargo.toml did not ask for |
| `asked_for_by_you` | The same kind of groups, for what your own Cargo.toml asks for |
| `switched_off` | Features that are off now: `crate`, `version`, `features` |
| `gone`, `updated` | Crates that left the build, and crates in another version: `crate`, `from`, `to` |
| `new_build_scripts` | Updated crates that run a build script now and did not before |
| `more_than_once` | Crates that are in the build in more versions than before |
| `changed_but_not_used` | Changes in Cargo.lock that this build does not use, for example for other platforms |
| `notes` | What you have to know to judge the result |

A group:

| Field | What it holds |
| --- | --- |
| `because_of` | `kind` is `updated` (with `crate`, `from`, `to`), `yours` (with `crate`), `unchanged` (with `crate`, `version`) or `outside` (tests or another platform asked, and cargo did not say who) |
| `way` | The way from your project to that crate |
| `features` | For each crate: `features` that somebody asks for, `through_those` that come along with them, `also_because_of`, and the `way` |
| `new_crates` | `crate`, `version`, `licence`, `first_of_licence`, `proc_macro`, `build_script` (`null` when the source was not at hand), `also_because_of`, `way` |
| `way_back` | `commands` that were tried on a copy, with `takes_away` and `of`, or `blocked_by` with the crate that needs the new version, or `null` |
