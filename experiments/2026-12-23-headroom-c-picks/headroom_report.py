"""Drafting for judge C instead of the deck score: checks, readings and the ceiling
(PROTOCOL.md).

    python headroom_report.py --results RESULTS --prep PREP --src BASE_COPY --judges C.json C+.json D.json \
        --sets ... --drafts 256 --json out.json

Head minus base (a2b353d), paired by draft, win-rate points, equal weight over
sets. Files are read one set at a time and slimmed.
"""

import argparse
import glob
import json
import os
import sys
from collections import Counter, defaultdict

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "2026-12-17-measurement"))
import grade  # noqa: E402  (puts the deck-value and Tools folders on the path)
import p3_checks  # noqa: E402
from p3_report import combine, fmt  # noqa: E402

BASE, POWER = "base", "gihwr-only"
C_HEADS = ("c-value", "c-value-2")
CANDIDATES = ("no-curve",) + C_HEADS
HEADS = CANDIDATES + (POWER,)
RULE_JUDGES = ("deck score", "C")
LITTLE, WORTH = 0.10, 0.30  # points on judge C: below, stop; at or above, check on game results
LEFT_OUT = 0.02    # largest share of a set's drafts without a graded deck
FACTS = ("score", "creatures", "removal", "n_colors", "off2_spells", "off2_pips", "lands", "duals", "q_mean")


def slim(d, graded, c_graded=None):
    """What the readings use of one draft. All heads score the same drafter picks
    (checked), so mean rank per draft is all the rank-regret slope reads."""
    p = d["picks"]
    return {**{k: d[k] for k in ("id", "skill", "games", "wins", "losses")},
            "keys": [(x[0], x[1]) for x in p], "tops": [x[5] for x in p],
            "picks": [[0, 0, float(np.mean([x[2] for x in p])), float(np.mean([x[3] for x in p]))]] if p else [],
            "off": d["off"], "sim": d["sim"] is not None, "graded": graded, "c_graded": c_graded,
            "short": bool(d["sim"] and d["sim"]["pool_size"] < 42)}


def load_set(results, code, grader, judges):
    """{label: {draft id: slim record}} of one set, its failures and seconds."""
    out, fails, seconds = defaultdict(dict), [], Counter()
    for path in sorted(glob.glob(os.path.join(results, "**", f"{code}-*.json"), recursive=True)):
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        label = data["label"]
        seconds[label] += data["seconds"]
        rows, facts = [], []
        for d in data["drafts"]:
            g = [grader.facts(code, {"sim": x}) if x else None for x in (d["sim"], d["c_deck"])]
            rows.append((d, g))
            facts += [x[0] for x in g if x]
        wins = {j.name: iter(j.win(facts)) for j in judges} if facts else {}
        for d, g in rows:
            # Rounded: a judge's last digit changes with how many decks it reads at once.
            graded = [x and {"win": {"deck score": round(x[1], 9),
                                     **{k: round(float(next(v)), 9) for k, v in wins.items()}},
                             "facts": {k: float(x[0][k]) for k in FACTS}} for x in g]
            if d["id"] in out[label]:
                fails.append(f"{code} {label}: draft {d['id']} twice")
            out[label][d["id"]] = slim(d, *graded)
    return dict(out), fails, seconds


def check(sets, expected, drafts):
    """R0's failures. Readings are shown only if there are none."""
    fails = [f"{c}: no results" for c in expected if c not in sets]
    for code, lab in sorted(sets.items()):
        base = lab.get(BASE, {})
        if len(base) != drafts:
            fails.append(f"{code}: base has {len(base)} drafts, not {drafts}")
        for head in HEADS:
            h = lab.get(head, {})
            if set(h) != set(base):
                fails.append(f"{code} {head}: drafts differ from base's ({len(set(h) ^ set(base))})")
                continue
            bad = [i for i in h if h[i]["keys"] != base[i]["keys"]]
            if bad:
                fails.append(f"{code} {head}: different picks scored in {len(bad)} drafts")
            if any(h[i]["sim"] != base[i]["sim"] for i in h):
                fails.append(f"{code} {head}: simulated different drafts from base")
            again = lab.get(f"check-{head}", {})
            if not again:
                fails.append(f"{code} {head}: base was not repeated in this job")
            elif any(i not in base or again[i] != base[i] for i in again):
                fails.append(f"{code} {head}: base repeated in this job differs from the base job")
        for label in (BASE,) + HEADS:
            x = [d for d in lab.get(label, {}).values() if d["sim"]]
            lost = sum(d["graded"] is None for d in x)
            if x and lost > LEFT_OUT * len(x):
                fails.append(f"{code} {label}: {lost} of {len(x)} simulated decks not graded")
    return fails


def paired(sets, head, get, base=BASE, which="graded"):
    out = {}
    for code, lab in sorted(sets.items()):
        h, b = lab[head], lab[base]
        out[code] = np.array([get({"graded": h[i][which]}) - get(b[i]) for i in b if h[i][which] and b[i]["graded"]], dtype=float)
    return out


def win(judge):
    return lambda d: d["graded"]["win"][judge]


def low(r):
    return r[0] - 1.96 * r[1]


def high(r):
    return r[0] + 1.96 * r[1]


def z(r):
    return r[0] / r[1] if r[1] else float(np.sign(r[0]) * np.inf) if r[0] else 0.0


def headroom(picks, build, d_picks):
    """The registered verdict (PROTOCOL.md), from the better C head's readings
    (mean, SE): on C, its picks alone and its picks with C choosing the deck too,
    and on D, its picks."""
    if picks[0] < LITTLE and build[0] < LITTLE:
        return "little headroom: stop scoring work"
    if picks[0] >= WORTH and high(d_picks) > 0:
        return "headroom: check on game results before any port"
    return "in between: no port, not a priority"


def top_changed(sets, head):
    n = changed = 0
    for lab in sets.values():
        for i, b in lab[BASE].items():
            n += len(b["tops"])
            changed += sum(x != y for x, y in zip(b["tops"], lab[head][i]["tops"]))
    return changed / n if n else float("nan")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--results", required=True)
    ap.add_argument("--prep", required=True)
    ap.add_argument("--src", required=True)
    ap.add_argument("--judges", nargs="+", required=True)
    ap.add_argument("--sets", nargs="+", required=True)
    ap.add_argument("--drafts", type=int, required=True)
    ap.add_argument("--smoke", action="store_true", help="Show readings but apply no rule")
    ap.add_argument("--json", required=True)
    args = ap.parse_args(argv)

    sys.path.insert(0, os.path.abspath(args.src))
    from features import App

    judges = [grade.Judge(p) for p in args.judges]
    names = ["deck score"] + [j.name for j in judges]
    sets, fails, seconds = {}, [], Counter()
    notes = {}
    for code in args.sets:
        grader = grade.Grader(args.prep, App)
        lab, f, s = load_set(args.results, code, grader, judges)
        fails += f
        seconds += s
        if lab:
            sets[code] = lab
        if grader.counts:
            notes[code] = grader.counts.get(code)
    fails += check(sets, args.sets, args.drafts)
    rep = {"sets": sorted(sets), "failures": fails, "notes": notes, "seconds": dict(seconds)}

    def save():
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump(rep, f, indent=1, default=float)

    print("# Drafting for judge C instead of the deck score\n")
    if args.smoke:
        print("**Smoke run: no number here is a result.**\n")
    print("Process hours: " + ", ".join(f"{k} {v / 3600:.1f}" for k, v in sorted(seconds.items())) + "\n")
    print("## R0, checks\n")
    if fails:
        print(f"**FAILED** ({len(fails)}):\n")
        for x in fails[:60]:
            print(f"- {x}")
        save()
        raise SystemExit(1)
    print(f"Passed: {len(sets)} sets, {args.drafts} drafts each; every head has the same drafts and scored the same "
          "drafter picks; base repeated in every head's job matches the base job; nearly every deck was graded.\n")
    print(f"Decks left out or noted: {notes or 'none'}.\n")

    print("## Readings, head minus main\n")
    print("Win-rate points (SE), z. Rank regret: change in the wins slope, positive is worse.\n")
    print("| head | drafts | " + " | ".join(names) + " | rank regret | top card changed |\n|"
          + "---|" * (len(names) + 4))
    rep["heads"] = {}
    for head in HEADS:
        per = {j: {c: combine({c: v}) for c, v in paired(sets, head, win(j)).items()} for j in names}
        al = {j: combine(paired(sets, head, win(j))) for j in names}
        reg, _, _ = p3_checks.read(sets, head, {}, lambda p, q, code: True, True, base=BASE)
        rank = reg["rank regret"]
        n = sum(len(v) for v in paired(sets, head, win("C")).values())
        e = rep["heads"][head] = {"readings": al, "per set": per, "rank regret": rank, "drafts": n,
                                  "top changed": top_changed(sets, head)}
        print(f"| {head} | {n} | " + " | ".join(fmt(*al[j]) for j in names)
              + f" | {rank[0]:+.4f} ({rank[1]:.4f}), {z(rank):+.1f} | {e['top changed']:.2%} |")
    print()

    p = rep["heads"][POWER]
    # Rank regret is too noisy at this size to be a check; it is shown above.
    power = {"judges": all(z(p["readings"][j]) <= -3 for j in RULE_JUDGES)}
    rep["power"] = power
    print("## Power (gihwr-only, known worse)\n")
    print("; ".join(f"{k}: {'has power' if v else '**no power**'}" for k, v in power.items()) + ".\n")

    print("## Ceiling: judge C's own reading, head minus main\n")
    print("Picks: Suggest Deck still chooses the deck. Picks and deck: C chooses among Suggest Deck's decks too.\n")
    print("| head | judge | picks | picks and deck | picks, against no-curve |\n|---|---|---|---|---|")
    rep["ceiling"] = {}
    for head in (BASE, "no-curve") + C_HEADS:
        rows = {}
        for j in names:
            rows[j] = [combine(paired(sets, head, win(j))), combine(paired(sets, head, win(j), which="c_graded")),
                       combine(paired(sets, head, win(j), base="no-curve"))]
            print(f"| {head} | {j} | " + " | ".join("-" if x[1] == 0 else fmt(*x) for x in rows[j]) + " |")
        rep["ceiling"][head] = rows
    best = max(C_HEADS, key=lambda h: rep["ceiling"][h]["C"][0][0])
    rep["best"] = best
    if args.smoke:
        rep["verdict"] = "smoke"
    elif not all(power.values()):
        rep["verdict"] = "void: no power"
    else:
        rep["verdict"] = headroom(rep["ceiling"][best]["C"][0], rep["ceiling"][best]["C"][1],
                                  rep["ceiling"][best]["D"][0])
    print(f"\nBetter C head: {best}. **Verdict:** {rep['verdict']}\n")

    print("\n## Deck facts, head minus main\n")
    print("| head | " + " | ".join(FACTS) + " |\n|" + "---|" * (len(FACTS) + 1))
    rep["facts"] = {}
    for head in HEADS:
        row = {k: combine(paired(sets, head, lambda d, k=k: d["graded"]["facts"][k])) for k in FACTS}
        rep["facts"][head] = row
        print(f"| {head} | " + " | ".join(f"{m:+.3f} ({se:.3f})" for m, se in row.values()) + " |")

    print("\n## By set (deck score judge; C)\n")
    print("| set | pools under 42 cards | " + " | ".join(CANDIDATES) + " |\n|---|---|" + "---|" * len(CANDIDATES))
    for code, lab in sorted(sets.items()):
        short = np.mean([d["short"] for d in lab[BASE].values()])
        print(f"| {code} | {short:.0%} | " + " | ".join(
            "; ".join(f"{m:+.3f} ({se:.3f})" for m, se in
                      (rep["heads"][h]["per set"][j][code] for j in RULE_JUDGES)) for h in CANDIDATES) + " |")
    save()


if __name__ == "__main__":
    main()
