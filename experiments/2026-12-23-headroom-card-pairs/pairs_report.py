"""Headroom B's report (PROTOCOL.md).

    python pairs_report.py RESULTS_DIR --sets BLB DFT ... [--json out.json]

Gains are 1e-4 log loss a game, each set weighing the same. SEs treat drafts as
independent. Exit 1 if a check (R0) fails: then no reading is shown.
"""

import argparse
import glob
import json
import math
import os
import sys

UNIT = 1e4
BAR = 3.0              # worth modeling, and the size of the planted synergies
TRIVIAL = 0.3          # a tenth of it
ROWS = (
    ("C - controls", "judge C over the player alone"),
    ("facts - C", "C's facts and lands, refit in the set"),
    ("colors - facts", "+ main colors"),
    ("cards - colors", "+ card names"),
    ("pairs - cards", "+ pairs of cards"),
    ("boost - cards", "LightGBM on facts and card counts, over card names"),
    ("cards - C", "card names, over C"),
    ("pairs - C", "pairs, over C"),
    ("boost - C", "LightGBM, over C"),
    ("cards-half - colors", "card names from half the drafts"),
    ("pairs-half - cards-half", "pairs from half the drafts"),
)


def mean(parts):
    """(gain, SE) with equal weight a set. parts: per set, a list of [sum, sum
    of squares by draft, games, drafts]."""
    g, v = [], []
    for cells in parts:
        games = sum(c[2] for c in cells)
        g.append(sum(c[0] for c in cells) / games)
        # The spread of the drafts around their own mean.
        v.append(sum(c[1] - c[0] ** 2 / c[3] for c in cells) / games ** 2)
    return UNIT * sum(g) / len(g), UNIT * math.sqrt(sum(v)) / len(g)


def load(folder, sets):
    got = {}
    for path in glob.glob(os.path.join(folder, "**", "*.json"), recursive=True):
        with open(path, encoding="utf-8") as f:
            r = json.load(f)
        got[r["set"]] = r["halves"]
    missing = [s for s in sets if s not in got or sorted(got[s]) != ["1", "2"]
               or any("gains" not in h or "planted" not in h for h in got[s].values())]
    return {s: got[s] for s in sets if s in got}, missing


def gain(res, name):
    return mean([[h["gains"][name] for h in halves.values()] for halves in res.values()])


def plant(res, kind, key):
    return mean([[h["planted"][kind][key] for h in halves.values()] for halves in res.values()])


def checks(res, missing):
    out = [("every set and both halves are there", not missing, ", ".join(missing) or "ok")]
    if missing:
        return out
    c = gain(res, "C - controls")
    out.append(("C beats the controls by 3 SEs", c[0] > 3 * c[1], f"{c[0]:+.2f} ({c[1]:.2f})"))
    n = plant(res, "none", "recovered")
    out.append((f"no synergy planted, none found (under 2 SEs or under {TRIVIAL})", n[0] < max(TRIVIAL, 2 * n[1]), f"{n[0]:+.2f} ({n[1]:.2f})"))
    return out


def verdict(pairs, boost, planted):
    """The protocol's rule. pairs, boost: (gain, SE) over card names; planted:
    {kind: recovered (gain, SE)}."""
    if any(g >= BAR and g > 1.96 * se for g, se in (pairs, boost)):
        return "WORTH MODELING"
    weak = min(planted.values())
    found = weak[0] > 1.96 * weak[1]
    below = weak[0] - pairs[0] > 1.96 * math.hypot(weak[1], pairs[1])
    if found and below and boost[0] + 1.96 * boost[1] < BAR:
        return "LITTLE SYNERGY"
    return "NOT USABLE FROM THIS DATA"


def cards_verdict(cards):
    return "HEADROOM IN CARD NAMES" if cards[0] >= BAR and cards[0] > 1.96 * cards[1] else "NO USEFUL HEADROOM IN CARD NAMES"


def report(res, missing):
    r0 = checks(res, missing)
    lines = ["# Headroom B: card names and pairs", "", "| check | passed | |", "|---|---|---|"]
    lines += [f"| {n} | {'yes' if ok else '**NO**'} | {d} |" for n, ok, d in r0]
    if not all(ok for _, ok, _ in r0):
        return lines + ["", "**R0 failed: no reading.**"], {"r0": False}
    rows = {name: gain(res, name) for name, _ in ROWS}
    lines += ["", "Gain, 1e-4 log loss a game (SE). A game-win-rate spread of 1 point is about 2.", "",
              "| over | what is added | gain |", "|---|---|---|"]
    lines += [f"| {n} | {what} | {rows[n][0]:+.2f} ({rows[n][1]:.2f}) |" for n, what in ROWS]
    planted = {k: plant(res, k, "recovered") for k in ("dense", "sparse")}
    lines += ["", "| planted synergy | there | recovered |", "|---|---|---|"]
    for k in ("dense", "sparse", "none"):
        t, g = plant(res, k, "there"), plant(res, k, "recovered")
        lines.append(f"| {k} | {t[0]:+.2f} ({t[1]:.2f}) | {g[0]:+.2f} ({g[1]:.2f}) |")
    synergy = verdict(rows["pairs - cards"], rows["boost - cards"], planted)
    names = cards_verdict(rows["cards - C"])
    lines += ["", f"**Card names: {names}.**", "", f"**Synergy: {synergy}.**", "",
              "| set | decks | cards | pairs | card names - C | pairs - card names | LightGBM - card names |",
              "|---|---|---|---|---|---|---|"]
    for s, halves in res.items():
        one, h = {s: halves}, list(halves.values())
        cells = " | ".join("{:+.2f} ({:.2f})".format(*gain(one, n)) for n in ("cards - C", "pairs - cards", "boost - cards"))
        lines.append(f"| {s} | {sum(x['decks'] for x in h)} | {h[0]['cards']} | {h[0]['pairs']} | {cells} |")
    return lines, {"r0": True, "gains": rows, "planted": planted, "cards": names, "synergy": synergy}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("folder")
    ap.add_argument("--sets", nargs="+", required=True)
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    lines, out = report(*load(args.folder, args.sets))
    print("\n".join(lines))
    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump(out, f, indent=1)
    return 0 if out["r0"] else 1


if __name__ == "__main__":
    sys.exit(main())
