"""Check a graded run, compare its arms pair by pair, and read the rule.

    python Tools/Experiments/compare.py report --experiment my_experiment.py graded/*.json.gz --json report.json
    python Tools/Experiments/compare.py same saved.json.gz again.json.gz --arms shipped

report shows no reading if a check fails. same requires matching units and arms
(or the selected arms), identical decks, and matching grades if both files are graded.
Run it on the base arm against a saved run, and on two runs with different
PYTHONHASHSEEDs. Needs only NumPy.
"""

import argparse
import gzip
import json
import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import experiment as ex  # noqa: E402
from pools import BASICS  # noqa: E402

MAX_LEFT_OUT = 0.05
Z95 = 1.96


def read(path):
    with gzip.open(path, "rt", encoding="utf-8") as f:
        return json.load(f)


# ---------------------------------------------------------------- checks
def finite(x):
    return type(x) in (int, float) and math.isfinite(x)


def judge_info(f):
    return f.get("judges") or [], f.get("judge_hashes")


def valid_judges(f):
    """Legacy runs have only names. New ones must identify each judge by content."""
    names, hashes = judge_info(f)
    if not names or len(names) != len(set(names)):
        return False
    if "judge_hashes" not in f:
        return True
    return (isinstance(hashes, dict) and set(hashes) == set(names)
            and all(isinstance(v, str) and v for v in hashes.values()))


def deck_faults(deck, measures):
    """What is wrong with one graded deck."""
    out = []
    if sum(deck["cards"].values()) != 40:
        out.append(f"{sum(deck['cards'].values())} cards")
    if any(k > deck["pool"].get(n, 0) for n, k in deck["cards"].items() if n not in BASICS):
        out.append("cards that aren't in the pool")
    grades = deck.get("grades") or {}
    for m in sorted(grades.keys() | set(measures)):
        if not finite(grades.get(m)):
            out.append(f"no {m}")
    return out


def gather(files, e):
    """({set: {unit: {arm: deck}}}, [failed checks]) from graded files, shards joined."""
    sets, fails, sampled, left_out, ratings = {}, [], {}, {}, {}
    if len({f.get("order", "halves") for f in files}) > 1:
        fails.append("some files were built on early ratings and graded on late ones, others on halves")
    grading = None
    names = {a.name for a in e.arms}
    for f in files:
        s = f["set"]
        units = sets.setdefault(s, {})
        if twice := set(units) & set(f["units"]):
            fails.append(f"{s}: {len(twice)} units are in two files")
        units.update(f["units"])
        sampled[s] = sampled.get(s, 0) + f["sampled"]
        left_out[s] = left_out.get(s, 0) + sum(f["left_out"].values())
        if not valid_judges(f):
            fails.append(f"{s}: invalid judge names or hashes")
        if grading is None:
            grading = judge_info(f)
        elif grading != judge_info(f):
            fails.append(f"{s}: files graded by different judges")
        if ratings.setdefault(s, f["ratings"]) != f["ratings"]:
            fails.append(f"{s}: files graded on different ratings")
    if set(sets) != set(e.units):
        fails.append(f"sets {sorted(sets)}, expected {sorted(e.units)}")
    for s, units in sorted(sets.items()):
        if sampled[s] != e.units.get(s):
            fails.append(f"{s}: {sampled[s]} units sampled, expected {e.units.get(s)}")
        if len(units) + left_out[s] != sampled[s]:
            fails.append(f"{s}: {len(units)} units read and {left_out[s]} left out of {sampled[s]}")
        if left_out[s] > MAX_LEFT_OUT * sampled[s]:
            fails.append(f"{s}: {left_out[s]} of {sampled[s]} units left out, over {MAX_LEFT_OUT:.0%}")
        judges, _ = grading
        only_changed = {r.measure for r in e.rules} - set(judges)  # cast where decks differ
        for i, decks in units.items():
            if set(decks) != names:
                fails.append(f"{s} {i}: arms {sorted(decks)}")
                continue
            base = decks[e.arms[0].name]
            if e.on == "pools" and any(d["pool"] != base["pool"] for d in decks.values()):
                fails.append(f"{s} {i}: arms used different pools")
            differ = any(d["cards"] != base["cards"] for d in decks.values())
            for arm, d in decks.items():
                fails += [f"{s} {i} {arm}: {x}" for x in deck_faults(d, [*judges, *(only_changed if differ else ())])]
    return sets, fails


def same(old, new, arms=()):
    """(decks compared, [differences]) between two built or graded files."""
    bad, n = [], 0
    for key in ("set", "sampled"):
        if old.get(key) != new.get(key):
            bad.append(f"different {key}: {old.get(key)} and {new.get(key)}")
    graded = "judges" in old and "judges" in new
    if graded:
        if not valid_judges(old) or not valid_judges(new):
            bad.append("invalid judge names or hashes")
        if judge_info(old) != judge_info(new):
            bad.append("different judges")
    judges = set(old.get("judges") or []) if graded else set()
    expected = sorted(set(arms) or {arm for f in (old, new) for decks in f["units"].values() for arm in decks})
    for i in sorted(old["units"].keys() | new["units"].keys()):
        if i not in old["units"] or i not in new["units"]:
            bad.append(f"{i}: missing unit")
            continue
        a, b = old["units"][i], new["units"][i]
        for arm in expected:
            if arm not in a or arm not in b:
                bad.append(f"{i} {arm}: missing arm")
                continue
            n += 1
            if a[arm]["cards"] != b[arm]["cards"]:
                bad.append(f"{i} {arm}: another deck")
            elif graded or ("grades" in a[arm] and "grades" in b[arm]):
                x, y = a[arm].get("grades") or {}, b[arm].get("grades") or {}
                for m in sorted(x.keys() | y.keys() | judges):
                    p, q = x.get(m), y.get(m)
                    if not finite(p) or not finite(q) or abs(p - q) > 1e-4:
                        bad.append(f"{i} {arm}: {m} {p} and {q}")
    return n, bad


# ---------------------------------------------------------------- statistics
def differences(units, arm, base, measure, changed=False):
    """arm - base for each unit; an unchanged deck is zero, or is left out with changed."""
    out = []
    for decks in units.values():
        a, b = decks[arm], decks[base]
        if a["cards"] != b["cards"]:
            out.append(a["grades"][measure] - b["grades"][measure])
        elif not changed:
            out.append(0.0)
    return out


def mean(x):
    """(mean, standard error, how many), with None for undefined estimates."""
    x = np.asarray(x, dtype=float)
    if len(x) < 2:
        return (float(x.mean()) if len(x) else None), None, len(x)
    return float(x.mean()), float(x.std(ddof=1) / len(x) ** 0.5), len(x)


def over_sets(readings):
    """The equal-weight mean of independent sets' readings."""
    m, se, n = zip(*readings)
    estimate = None if None in m else sum(m) / len(m)
    error = None if None in se else math.sqrt(sum(x * x for x in se)) / len(se)
    return estimate, error, sum(n)


def holds(rule, r):
    """Whether a reading (mean, SE, n) meets a rule. A reading with no SE never does."""
    m, se, _ = r
    if not (finite(m) and finite(se)):
        return False
    return ((rule.at_least is None or m >= rule.at_least)
            and (rule.ses is None or m >= rule.ses * se and m > 0)
            and (rule.above is None or m - Z95 * se > rule.above)
            and (rule.below is None or m + Z95 * se < rule.below))


def words(rule):
    parts = [f"at least {rule.at_least:+g}" if rule.at_least is not None else "",
             f"{rule.ses:g} SEs above 0" if rule.ses is not None else "",
             f"95% interval above {rule.above:+g}" if rule.above is not None else "",
             f"95% interval below {rule.below:+g}" if rule.below is not None else ""]
    return f"{rule.measure}: " + ", ".join(p for p in parts if p) + (" (changed decks)" if rule.changed else "")


def fmt(r):
    return "n/a" if not finite(r[1]) else f"{r[0]:+.3f} ({r[1]:.3f})"


def read_arm(sets, e, arm):
    """{"measures": {set: {measure: reading}}, "rules": [[rule, {set: [reading, holds]}]], "passes"}."""
    base = e.arms[0].name
    sample = next(iter(next(iter(sets.values())).values()))[base]["grades"]
    measures = [m for m in sample if all(m in d[base]["grades"] and m in d[arm]["grades"]
                                        for u in sets.values() for d in u.values())]
    out = {"measures": {s: {m: mean(differences(u, arm, base, m)) for m in measures} for s, u in sets.items()},
           "changed": {s: float(np.mean([d[arm]["cards"] != d[base]["cards"] for d in u.values()])) for s, u in sets.items()},
           "rules": []}
    if len(sets) > 1:
        out["measures"]["mean of sets"] = {m: over_sets([out["measures"][s][m] for s in sets]) for m in measures}
    for rule in e.rules:
        got = {s: mean(differences(u, arm, base, rule.measure, rule.changed)) for s, u in sets.items()}
        if not e.each_set:
            got = {"mean of sets": over_sets(list(got.values()))}
        out["rules"].append([words(rule), {s: [r, holds(rule, r)] for s, r in got.items()}])
    out["passes"] = all(ok for _, by in out["rules"] for _, ok in by.values())
    return out


def report(files, e, out=print):
    """Write the report; returns its numbers, or None if a check failed."""
    sets, fails = gather(files, e)
    out("# Experiment report\n\n## Checks\n")
    if fails:
        out(f"**{len(fails)} failed, so no reading is shown.**\n")
        for x in fails[:50]:
            out(f"- {x}")
        return None
    out("All passed: " + ", ".join(f"{s} {len(u)} of {e.units[s]} units" for s, u in sorted(sets.items())) + ".")
    base, rep = e.arms[0].name, {}
    for arm in e.arms[1:]:
        r = rep[arm.name] = read_arm(sets, e, arm.name)
        out(f"\n## {arm.name} − {base}: {'**passes**' if r['passes'] else '**does not pass**'}\n")
        cols = list(next(iter(r["rules"]))[1])
        out("| rule | " + " | ".join(cols) + " |\n|---|" + "---|" * len(cols))
        for text, by in r["rules"]:
            out(f"| {text} | " + " | ".join(f"{fmt(x)} {'yes' if ok else '**no**'}" for x, ok in by.values()) + " |")
        measures = list(next(iter(r["measures"].values())))
        out("\nEvery unit, points (SE):\n\n| set | decks changed | " + " | ".join(measures) + " |\n|---|---|" + "---|" * len(measures))
        for s, by in r["measures"].items():
            share = f"{r['changed'][s]:.1%}" if s in r["changed"] else ""
            out(f"| {s} | {share} | " + " | ".join(fmt(by[m]) for m in measures) + " |")
        if not any(r["changed"].values()):
            out("\nThis arm never changed a deck. Check that its setting names the module that reads it.")
    return rep


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("report")
    r.add_argument("graded", nargs="+", help="From lab.py grade; a set's shards are joined")
    r.add_argument("--experiment", required=True)
    r.add_argument("--json", help="Also write the numbers here")
    s = sub.add_parser("same")
    s.add_argument("old")
    s.add_argument("new")
    s.add_argument("--arms", nargs="+", default=[], help="Require only these arms (default: all arms in either file)")
    s.add_argument("--least", type=int, default=1, help="Fail if fewer decks than this can be compared")
    args = ap.parse_args(argv)
    if args.cmd == "same":
        n, bad = same(read(args.old), read(args.new), args.arms)
        print(f"{n} decks compared, {len(bad)} differences")
        for x in bad[:20]:
            print(f"- {x}")
        return int(bool(bad) or n < args.least)
    rep = report([read(p) for p in args.graded], ex.load(args.experiment))
    if rep is None:
        return 1
    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump(rep, f, indent=1, allow_nan=False)
    return 0


if __name__ == "__main__":
    sys.exit(main())
