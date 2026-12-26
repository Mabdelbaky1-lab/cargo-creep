"""Puts the results of updates.py into one table: python3 tests/real/table.py *.json"""

import json, sys

results = sorted((json.load(open(name)) for name in sys.argv[1:]), key=lambda result: result["project"].lower())
print("| Project | Updates | Features crept in | New code that runs while building | Errors | Median time |")
print("| --- | ---: | ---: | ---: | ---: | ---: |")
for r in results:
    print(f"| {r['project']} | {r['updates']} | {r['with_features']} | {r['with_code_while_building']} | {r['errors']} | {r['median_seconds']:.1f} s |")
total = lambda key: sum(result[key] for result in results)
print(f"| **All** | **{total('updates')}** | **{total('with_features')}** | **{total('with_code_while_building')}** | **{total('errors')}** | |")

backs = {key: sum(r["way_back"][key] for r in results) for key in ("all", "part", "blocked", "none")}
print(f"\nThe way back: took all of it away {backs['all']} times, a part {backs['part']} times, blocked by a new requirement {backs['blocked']} times, unknown {backs['none']} times.")
print(f"Groups without an update behind them: {total('unchanged')}, asked for outside the build: {total('outside')}.")
print(f"No Cargo.toml changed in {total('without_manifest')} commits. Called yours anyway: {[r['project'] + ' ' + c[:8] for r in results for c in r['wrong_yours']] or 'never'}.")
print(f"A single updated crate let something in {total('single')} times. Somebody else was blamed: {[r['project'] + ' ' + c[:8] + ' ' + str(w) for r in results for c, w in r['wrong_culprit']] or 'never'}.")
builds = [build for r in results for build in r["builds"] if build["built"]]
wrong = [entry for build in builds for entry in build["wrong"]]
print(f"Compared with {len(builds)} pairs of real builds: {sum(b['crates_compared'] for b in builds)} crates, {len(wrong)} different.")
for entry in wrong[:20]:
    print(f"- {entry['crate']}: the builds say {entry['real']}, cargo creep says {entry['told']}")
print("\nThe preview of `cargo update` on the newest state:")
for r in results:
    p = r["preview"]
    print(f"- {r['project']}: {p['error'] or str(p['updated']) + ' updates'}, {p['seconds']} s, files {'untouched' if p['untouched'] else 'CHANGED'}")
for r in results:
    for row in r["rows"]:
        if row["error"]:
            print(f"\n{r['project']} {row['commit'][:10]}:\n```\n{row['error'][-600:]}\n```")
