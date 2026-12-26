"""Tries cargo creep on real updates of well-known projects.

For every commit that changed Cargo.lock it compares the commit with the one before, and writes down what crept in,
whether the way back works, how long it took, and every error. With --builds it also compares the features with those
that a real `cargo check` reports for both commits, which is a second and independent source.

    python3 tests/real/updates.py target/release/cargo-creep BurntSushi/ripgrep --most 40 --builds 3 > ripgrep.json
"""

import argparse, json, os, statistics, subprocess, sys, tempfile, time


def run(command, folder, seconds=600):
    return subprocess.run(command, cwd=folder, capture_output=True, text=True, timeout=seconds)


def creep(program, folder, old, new):
    start = time.time()
    done = run([program, "--from", old, "--to", new, "--json"], folder)
    if done.returncode:
        return None, done.stderr.strip()[-900:], time.time() - start
    return json.loads(done.stdout), None, time.time() - start


def features_of_build(folder, commit):
    """What `cargo check` itself says about every crate that it compiled: {name: {version: features}}."""
    run(["git", "checkout", "-q", "--force", commit], folder)
    done = run(["cargo", "check", "--workspace", "--locked", "--message-format=json", "--quiet"], folder, 1500)
    if done.returncode:
        return None
    found = {}
    for line in done.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message["package_id"].startswith("registry+"):
            name, version = message["package_id"].rsplit("#", 1)[1].split("@")
            found.setdefault(name, {}).setdefault(version, set()).update(message["features"])
    return found


def check_against_builds(folder, old, new, told):
    """Every feature that is new in the real builds has to be told, and nothing else."""
    before, after = features_of_build(folder, old), features_of_build(folder, new)
    if before is None or after is None:
        return {"built": False}
    said = {}
    for group in told["crept_in"] + told["asked_for_by_you"]:
        for crate in group["features"]:
            said.setdefault(crate["crate"], set()).update(crate["features"] + crate["through_those"])
    wrong = []
    compared = 0
    for name, versions in after.items():
        if len(versions) != 1 or len(before.get(name, {})) != 1:
            continue  # With two versions side by side it is not clear which one to compare.
        compared += 1
        real = next(iter(versions.values())) - next(iter(before[name].values()))
        if real != said.get(name, set()):
            wrong.append({"crate": name, "real": sorted(real), "told": sorted(said.get(name, set()))})
    return {"built": True, "crates_compared": compared, "wrong": wrong}


def main():
    options = argparse.ArgumentParser()
    options.add_argument("program")
    options.add_argument("project")
    options.add_argument("--most", type=int, default=40)
    options.add_argument("--builds", type=int, default=0)
    options = options.parse_args()
    program = os.path.abspath(options.program)

    with tempfile.TemporaryDirectory() as work:
        folder = os.path.join(work, "project")
        run(["git", "clone", "-q", "--filter=blob:none", f"https://github.com/{options.project}", folder], work)
        log = run(["git", "log", "--first-parent", "--format=%H %P", f"-{options.most}", "--", "Cargo.lock"], folder).stdout
        rows, builds = [], options.builds
        for line in log.splitlines():
            commit, *parents = line.split()
            if not parents:
                continue
            told, error, seconds = creep(program, folder, parents[0], commit)
            row = {"commit": commit, "seconds": round(seconds, 2), "error": error}
            if told:
                groups = told["crept_in"]
                changed = run(["git", "diff", "--name-only", parents[0], commit], folder).stdout.splitlines()
                manifests = [name for name in changed if name.endswith("Cargo.toml") or ".cargo/" in name]
                culprits = {group["because_of"].get("crate") for group in groups}
                only = {update["crate"] for update in told["updated"]}
                backs = [(group["way_back"], group) for group in groups if group["because_of"]["kind"] == "updated"]
                row |= {
                    "updated": len(told["updated"]),
                    "features": sum(len(c["features"]) + len(c["through_those"]) for g in groups for c in g["features"]),
                    "crates": sum(len(g["new_crates"]) for g in groups),
                    "code_while_building": sum(bool(c["build_script"] or c["proc_macro"]) for g in groups for c in g["new_crates"]),
                    "own_features": sum(len(c["features"]) for g in told["asked_for_by_you"] for c in g["features"]),
                    "way_back": {
                        "all": sum(bool(w) and "commands" in w and w["takes_away"] == w["of"] for w, _ in backs),
                        "part": sum(bool(w) and "commands" in w and w["takes_away"] < w["of"] for w, _ in backs),
                        "blocked": sum(bool(w) and "blocked_by" in w for w, _ in backs),
                        "none": sum(not w for w, _ in backs),
                    },
                    "unchanged": sum(g["because_of"]["kind"] == "unchanged" for g in groups),
                    "outside": sum(g["because_of"]["kind"] == "outside" for g in groups),
                    # Nothing can be yours when no Cargo.toml has changed.
                    "manifests_changed": bool(manifests),
                    "wrong_yours": bool(told["asked_for_by_you"]) and not manifests,
                    # When a single crate was updated, nobody else can be to blame.
                    "single": len(only) == 1 and bool(culprits),
                    "wrong_culprit": sorted(map(str, culprits - only)) if len(only) == 1 else [],
                    "example": [
                        {"by": g["because_of"], "features": [[c["crate"], c["features"]] for c in g["features"]][:4]}
                        for g in groups
                        if g["features"]
                    ][:3],
                }
                if builds and row["features"]:
                    row["builds"] = check_against_builds(folder, parents[0], commit, told)
                    builds -= row["builds"]["built"]
            rows.append(row)
            print(json.dumps(row)[:300], file=sys.stderr, flush=True)

        # The newest state, with everything that `cargo update` would do to it today.
        run(["git", "checkout", "-q", "--force", "origin/HEAD"], folder)
        before = run(["git", "status", "--porcelain", "--ignored"], folder).stdout
        start = time.time()
        done = run([program, "preview", "--json"], folder)
        preview = {"seconds": round(time.time() - start, 2), "error": done.stderr.strip()[-900:] if done.returncode else None}
        preview["untouched"] = run(["git", "status", "--porcelain", "--ignored"], folder).stdout == before
        if not done.returncode:
            told = json.loads(done.stdout)
            preview |= {"updated": len(told["updated"]), "crept_in": [group["because_of"] for group in told["crept_in"]][:5]}

    good = [row for row in rows if not row["error"]]
    updates = [row for row in good if row["updated"]]
    json.dump(
        {
            "project": options.project,
            "commits": len(rows),
            "errors": len(rows) - len(good),
            "updates": len(updates),
            "with_features": sum(row["features"] > 0 for row in updates),
            "with_code_while_building": sum(row["code_while_building"] > 0 for row in updates),
            "way_back": {key: sum(row["way_back"][key] for row in good) for key in ("all", "part", "blocked", "none")},
            "unchanged": sum(row["unchanged"] for row in good),
            "outside": sum(row["outside"] for row in good),
            "without_manifest": sum(not row["manifests_changed"] for row in good),
            "wrong_yours": [row["commit"] for row in good if row["wrong_yours"]],
            "single": sum(row["single"] for row in good),
            "wrong_culprit": [[row["commit"], row["wrong_culprit"]] for row in good if row["wrong_culprit"]],
            "median_seconds": statistics.median([row["seconds"] for row in rows]) if rows else 0,
            "slowest": max([row["seconds"] for row in rows], default=0),
            "builds": [row["builds"] for row in good if "builds" in row],
            "preview": preview,
            "rows": rows,
        },
        sys.stdout,
        indent=1,
    )


main()
