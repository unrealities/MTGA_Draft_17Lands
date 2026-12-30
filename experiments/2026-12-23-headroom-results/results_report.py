"""The verdict: do game results back drafting for judge C? (PROTOCOL.md)

    python results_report.py fit/ --sets BLB ... --json out/report.json

Sets with LEAST fresh decks or more weigh the same; the others are left out.
Exit 1 if a check (R0) fails: then no reading is shown.
"""

import argparse
import glob
import json
import math
import os
import sys

HEAD, OTHER, BAD = "c-value-2", "c-value", "gihwr-only"
LEAST = 20000
BAR = 0.30
Z95 = 1.96
C_SAID = 0.707  # headroom A's own reading of HEAD on C, over 19 sets
VIEWS = ("facts", "judges")


def mean(cells):
    """[mean, SE] of [value, SE] cells, one a set."""
    return [sum(m for m, _ in cells) / len(cells), math.sqrt(sum(s * s for _, s in cells)) / len(cells)]


def over(res, key, view, head):
    return mean([r[key][view][head] for r in res.values()])


def deals(res, view):
    z = [x for r in res.values() for x in r["deals"][view]]
    m = sum(z) / len(z)
    return m, math.sqrt(sum((x - m) ** 2 for x in z) / (len(z) - 1)), len(z)


def checks(every, res, sets):
    missing = [s for s in sets if s not in every]
    out = [("every set is there", not missing, ", ".join(missing) or "ok")]
    if missing or not res:
        return out
    says = sum(r["says"][HEAD]["C"] for r in every.values()) / len(every)
    out.append(("C reads the decks as in headroom A (within 0.10)", abs(says - C_SAID) < 0.10, f"{says:+.3f}"))
    for v in VIEWS:
        m, sd, n = deals(res, v)
        ok = abs(m) < 3 / math.sqrt(n) and abs(sd - 1) < 3 / math.sqrt(2 * n)
        out.append((f"random results read zero, with the right SE ({v})", ok, f"mean z {m:+.2f}, spread {sd:.2f}, {n} deals"))
        b = over(res, "readings", v, BAD)
        out.append((f"gihwr-only reads worse by 3 SEs ({v})", b[0] < -3 * b[1], f"{b[0]:+.3f} ({b[1]:.3f})"))
    return out


def passes(r):
    return r[0] >= BAR and r[0] - Z95 * r[1] > 0


def verdict(facts, judges, facts_bare, judges_bare):
    """The protocol's rule on [points, SE] readings with and without player controls."""
    both = (facts, judges)
    if all(passes(r) for r in both):
        lean = [r[0] - max(0.0, b[0] - r[0]) for r, b in zip(both, (facts_bare, judges_bare))]
        return "SUPPORTED" if min(lean) > 0 else "SUPPORTED, WEAKLY"
    if all(m + Z95 * s < BAR for m, s in both):
        return "NOT WORTH IT"
    return "NOT SETTLED"


def report(every, sets):
    res = {s: r for s, r in sorted(every.items()) if r["decks"] >= LEAST}
    r0 = checks(every, res, sets)
    lines = ["# Do game results back drafting for judge C?", ""]
    if any(r["smoke"] for r in every.values()):
        lines += ["**SMOKE RUN: results dealt at random. Nothing here is a finding.**", ""]
    lines += ["| check | passed | |", "|---|---|---|"] + [f"| {n} | {'yes' if ok else '**NO**'} | {d} |" for n, ok, d in r0]
    if not all(ok for _, ok, _ in r0):
        return lines + ["", "**R0 failed: no reading.**"], {"r0": False}
    cell = lambda r: f"{r[0]:+.3f} ({r[1]:.3f})"  # noqa: E731
    lines += ["", f"{len(res)} sets with {LEAST:,} fresh decks or more: {sum(r['decks'] for r in res.values()):,} decks, "
              f"{sum(r['games'] for r in res.values()):,} games. Points of game win rate (SE), head less base.", "",
              "| head | C says | D says | results on the facts | without player controls | results on the judges | without player controls |",
              "|---|---|---|---|---|---|---|"]
    out = {"r0": True, "sets": list(res), "readings": {}}
    for h in (HEAD, OTHER, BAD):
        says = [sum(r["says"][h][j] for r in res.values()) / len(res) for j in "CD"]
        row = [over(res, k, v, h) for v in VIEWS for k in ("readings", "without players")]
        out["readings"][h] = {"C": says[0], "D": says[1], "facts": row[0], "facts bare": row[1], "judges": row[2], "judges bare": row[3]}
        lines.append(f"| {h} | {says[0]:+.3f} | {says[1]:+.3f} | " + " | ".join(map(cell, row)) + " |")
    x = out["readings"][HEAD]
    out["verdict"] = verdict(x["facts"], x["judges"], x["facts bare"], x["judges bare"])
    out["slopes"] = {k: mean([r["slopes"][k] for r in res.values()]) for k in ("deck score", "C", "D")}
    lines += ["", f"**Verdict: {out['verdict']}**", "", "Slopes when results weigh all three (1 for C or D is belief in full): "
              + ", ".join(f"{k} {m:.3f} ({s:.3f})" for k, (m, s) in out["slopes"].items()) + ".", "",
              f"| set | fresh decks | C says | D says | on the facts, {HEAD} | on the judges, {HEAD} |", "|---|---|---|---|---|---|"]
    for s, r in sorted(every.items()):
        says = r["says"][HEAD]
        got = [cell(r["readings"][v][HEAD]) for v in VIEWS] if s in res else ["left out", "left out"]
        lines.append(f"| {s} | {r['decks']:,} | {says['C']:+.3f} | {says['D']:+.3f} | {got[0]} | {got[1]} |")
    return lines, out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("folder")
    ap.add_argument("--sets", nargs="+", required=True)
    ap.add_argument("--json", required=True)
    args = ap.parse_args(argv)
    every = {}
    for path in glob.glob(os.path.join(args.folder, "**", "*.json"), recursive=True):
        with open(path, encoding="utf-8") as f:
            r = json.load(f)
        every[r["set"]] = r
    lines, out = report(every, args.sets)
    print("\n".join(lines))
    with open(args.json, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1)
    return 0 if out["r0"] else 1


if __name__ == "__main__":
    sys.exit(main())
