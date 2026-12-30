"""The verdict (PROTOCOL.md).

    python set_report.py read/ --sets LTR NEO EOE --drafts 1000 --json out/report.json

Exit 1 if a check (R0) fails: then no reading is shown.
"""

import argparse
import glob
import json
import math
import os
import sys

FIRST, SECOND, LOW = "LTR", "NEO", "EOE"  # NEO for SNC: the protocol's amendment
GRADERS = ("facts", "names")
SHIP, GEN = "set-facts - shipped", "set-facts - general"
GAIN, OVER = 0.30, 0.15   # over the shipped advisor; over the general score
Z = 1.96


def mean(cells):
    return [sum(m for m, _ in cells) / len(cells), math.sqrt(sum(s * s for _, s in cells)) / len(cells)]


def passes(r, bar):
    return r[0] >= bar and r[0] - Z * r[1] > 0


def under(r, bar):
    return r[0] + Z * r[1] < bar


def checks(res, sets, drafts):
    missing = [s for s in sets if s not in res]
    out = [("every set is there", not missing, ", ".join(missing) or "ok")]
    if missing:
        return out
    least = min(r["read"] / drafts for r in res.values())
    out.append(("at least 97% of the drafts are read in every set", least >= 0.97, f"{least:.1%}"))
    for g in GRADERS:
        z = [x for r in res.values() for x in r["deals"][g]]
        m = sum(z) / len(z)
        sd = math.sqrt(sum((x - m) ** 2 for x in z) / (len(z) - 1))
        ok = abs(m) < 3 / math.sqrt(len(z)) and abs(sd - 1) < 3 / math.sqrt(2 * len(z))
        out.append((f"random results read zero, with the right SE ({g})", ok, f"mean z {m:+.2f}, spread {sd:.2f}, {len(z)} deals"))
        bad = {s: r["readings"][g]["gihwr-only - shipped"] for s, r in res.items()}
        worst = max(m / se for m, se in bad.values())
        out.append((f"win rate alone reads worse by 3 SEs in every set ({g})", worst < -3, f"closest {worst:+.1f} SEs"))
    return out


def verdict(res):
    """The protocol's rule."""
    at = lambda s, g, p: res[s]["readings"][g][p]  # noqa: E731
    over = {g: mean([at(s, g, GEN) for s in (FIRST, SECOND)]) for g in GRADERS}
    if all(under(at(FIRST, g, SHIP), GAIN) for g in GRADERS) or all(under(at(FIRST, g, GEN), OVER) for g in GRADERS):
        return "DROP IT", over
    if all(passes(at(s, g, SHIP), GAIN) for s in (FIRST, SECOND) for g in GRADERS) and all(passes(over[g], OVER) for g in GRADERS):
        if all(at(LOW, g, GEN)[0] >= at(FIRST, g, GEN)[0] for g in GRADERS):
            return "WORKS, BUT NOT FOR THE REASON GIVEN", over
        lean = [at(s, g, SHIP)[0] - abs(at(s, g, SHIP)[0] - res[s]["without players"][g][SHIP][0])
                for s in (FIRST, SECOND) for g in GRADERS]
        return ("WORKS" if min(lean) > 0 else "WORKS, WEAKLY"), over
    return "NOT SETTLED", over


def report(res, sets, drafts):
    r0 = checks(res, sets, drafts)
    lines = ["# Drafting by a set's own facts", ""]
    if any(r["smoke"] for r in res.values()):
        lines += ["**SMOKE RUN: results dealt at random. Nothing here is a finding.**", ""]
    lines += ["| check | passed | |", "|---|---|---|"] + [f"| {n} | {'yes' if ok else '**NO**'} | {d} |" for n, ok, d in r0]
    if not all(ok for _, ok, _ in r0):
        return lines + ["", "**R0 failed: no reading.**"], {"r0": False}
    what, over = verdict(res)
    cell = lambda r: f"{r[0]:+.3f} ({r[1]:.3f})"  # noqa: E731
    lines += ["", f"**Verdict: {what}**", "", "Set-facts less general, mean of " + f"{FIRST} and {SECOND}: "
              + ", ".join(f"{cell(over[g])} on {g}" for g in GRADERS) + ".", "",
              "Points of game win rate (SE), by the set's own results.", "",
              "| set | arms | decks differ | on facts | without player controls | on names | without player controls |",
              "|---|---|---|---|---|---|---|"]
    for s in sets:
        for p in res[s]["readings"]["facts"]:
            row = [cell(res[s][k][g][p]) for g in GRADERS for k in ("readings", "without players")]
            lines.append(f"| {s} | {p} | {res[s]['differ'][p]:.0%} | " + " | ".join(row) + " |")
    judges = list(res[sets[0]]["judges"][SHIP])
    lines += ["", "The same, by the general judges:", "", "| set | arms | " + " | ".join(judges) + " |", "|---|---|" + "---|" * len(judges)]
    for s in sets:
        for p, by in res[s]["judges"].items():
            lines.append(f"| {s} | {p} | " + " | ".join(cell(by[j]) for j in judges) + " |")
    lines += ["", "| set | decks | games | set's fit over judge C, 1e-4 log loss a game | card ridge |", "|---|---|---|---|---|"]
    lines += [f"| {s} | {res[s]['decks']:,} | {res[s]['games']:,} | {cell(res[s]['prediction'])} | {res[s]['ridge names']} |" for s in sets]
    lines += ["", "Each half of the drafts, set-facts less shipped: "
              + "; ".join(f"{s} {g} " + " and ".join(cell(x) for x in res[s]["by half"][g][SHIP]) for s in sets for g in GRADERS) + ".",
              "", "Mean facts of the decks:", ""]
    arms = list(res[sets[0]]["facts"])
    lines += ["| set | fact | " + " | ".join(arms) + " |", "|---|---|" + "---|" * len(arms)]
    for s in sets:
        for f in ("score", "creatures", "removal", "early", "heavy", "cmc_mean", "q_mean", "n_colors", "off2_spells", "lands", "duals"):
            lines.append(f"| {s} | {f} | " + " | ".join(f"{res[s]['facts'][a][f]:.2f}" for a in arms) + " |")
    return lines, {"r0": True, "verdict": what, "over general": over, "sets": res}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("folder")
    ap.add_argument("--sets", nargs="+", required=True)
    ap.add_argument("--drafts", type=int, required=True)
    ap.add_argument("--json", required=True)
    args = ap.parse_args(argv)
    res = {}
    for path in glob.glob(os.path.join(args.folder, "**", "*.json"), recursive=True):
        with open(path, encoding="utf-8") as f:
            r = json.load(f)
        res[r["set"]] = r
    lines, out = report(res, args.sets, args.drafts)
    print("\n".join(lines))
    with open(args.json, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1)
    return 0 if out["r0"] else 1


if __name__ == "__main__":
    sys.exit(main())
