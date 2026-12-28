# Changes

## 0.1.0 (28 December 2026)

The first version.

- Shows which features were switched on since a commit, in which crate, and which updated crate let them in.
- `cargo creep preview` shows the same before you run `cargo update`, and changes nothing.
- Points out new crates that run code while they are built, crates that are in the build more than once, and the first crate under a new licence.
- Tries the way back on a copy before it prints it.
- Output for the terminal, for pull requests and as JSON, `--deny` for CI, and a GitHub action.
