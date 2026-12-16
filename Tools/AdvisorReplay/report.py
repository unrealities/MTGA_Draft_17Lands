"""Compare two replays of the same drafts and write a Markdown report.

    python Tools/AdvisorReplay/report.py results/*.json > summary.md

Each input is a replay.py result labelled base or head. Drafts are paired by
draft_id, so differences between base and head come with paired bootstrap
standard errors.
"""

import argparse
import json
from collections import defaultdict

import numpy as np

LABELS = ("base", "head")

# A drafter counts as strong with a 60%+ game win rate over 50+ games.
STRONG_WIN_RATE = 0.6
STRONG_MIN_GAMES = 50

BOOTSTRAP_SAMPLES = 200

# (column title, which drafters, which picks).
PICK_COLUMNS = [
    ("all drafters", "all", lambda pack, pick: True),
    ("strong drafters", "strong", lambda pack, pick: True),
    ("strong, pack 1", "strong", lambda pack, pick: pack == 1),
    ("strong, pack 3", "strong", lambda pack, pick: pack == 3),
    ("strong, picks 1-4", "strong", lambda pack, pick: pick <= 4),
]


def load(paths):
    """{label: {set: {draft_id: draft}}}, with common drafts and scored picks."""
    runs = {label: defaultdict(dict) for label in LABELS}
    for path in paths:
        with open(path, encoding="utf-8") as f:
            result = json.load(f)
        drafts = runs[result["label"]][result["set"]]
        for draft in result["drafts"]:
            drafts[draft["id"]] = draft
    for code in set(runs["base"]) | set(runs["head"]):
        both = runs["base"][code].keys() & runs["head"][code].keys()
        for label in LABELS:
            runs[label][code] = {i: runs[label][code][i] for i in sorted(both)}
        for draft_id in both:
            base = runs["base"][code][draft_id]
            head = runs["head"][code][draft_id]
            shared = {tuple(p[:2]) for p in base["picks"]}.intersection(
                tuple(p[:2]) for p in head["picks"]
            )
            for draft in (base, head):
                draft["picks"] = [p for p in draft["picks"] if tuple(p[:2]) in shared]
    return runs


def flat(runs, label):
    """label's drafts in one list, set by set (the same order for base and head)."""
    return [d for code in sorted(runs[label]) for d in runs[label][code].values()]


def is_strong(draft):
    return (draft["skill"] or 0) >= STRONG_WIN_RATE and (
        draft["games"] or 0
    ) >= STRONG_MIN_GAMES


def is_complete(draft):
    """Finished events only, so wins aren't cut short by the dump date."""
    return draft["wins"] == 7 or draft["losses"] == 3


def agreement(drafts, column, rank_field=2):
    """(top-1 %, top-3 %) of the picks in column, for drafts as a list."""
    _, who, which = column
    ranks = [
        p[rank_field]
        for d in drafts
        if who == "all" or is_strong(d)
        for p in d["picks"]
        if which(p[0], p[1])
    ]
    if not ranks:
        return None
    ranks = np.array(ranks)
    return 100 * (ranks == 0).mean(), 100 * (ranks < 3).mean()


def top1_per_draft(drafts):
    """Each draft's (top-1 matches, picks scored), for bootstrapping."""
    return np.array(
        [[sum(p[2] == 0 for p in d["picks"]), len(d["picks"])] for d in drafts],
        dtype=float,
    )


# --- Event wins ---------------------------------------------------------------


def _dummies(values):
    """Indicator columns for each value but the first."""
    levels = sorted(set(values), key=str)[1:]
    return [np.array([float(v == level) for v in values]) for level in levels]


def skill_bin(skill):
    """The drafter's win rate bucket in a bin 0.04 wide from 0.30: 0.30 and 0.32
    are bin 0, 0.34 and 0.36 bin 1, and so on to bin 11 for 0.74 and above.

    17Lands gives the win rate in steps of 0.02. This counts in whole percentage
    points, because float division doesn't: (0.42 - 0.30) // 0.04 is 2.0, not 3.
    """
    if skill is None:
        return None
    points = min(max(round(skill * 100), 30), 74)
    return (points - 30) // 4


def controls(drafts, sets):
    """Intercept plus set, skill bucket and games bucket indicators."""
    skill = [skill_bin(d["skill"]) for d in drafts]
    columns = _dummies(sets) + _dummies(skill) + _dummies([d["games"] for d in drafts])
    return np.column_stack([np.ones(len(drafts)), *columns])


def wins_slope(x, wins, ctrl):
    """Δevent wins per +1 SD of x, controlling for ctrl's columns (least squares)."""
    if np.ptp(x) == 0:
        return np.nan
    scaled = (x - x.mean()) / x.std()
    # Only variation that remains after controlling for set and player can
    # identify a slope. A constant missed-top rate has no effect to estimate.
    residual = scaled - ctrl @ np.linalg.lstsq(ctrl, scaled, rcond=None)[0]
    if np.allclose(residual, 0):
        return np.nan
    return (residual @ (wins - wins.mean())) / (residual @ residual)


def within_set(values, sets):
    """values as z-scores within each set (scores aren't comparable across sets)."""
    out = np.zeros(len(values))
    for code in set(sets):
        idx = [i for i, s in enumerate(sets) if s == code]
        v = values[idx]
        if np.ptp(v) > 0:
            out[idx] = (v - v.mean()) / v.std()
    return out


def bootstrap(fn, n, samples=BOOTSTRAP_SAMPLES, seed=0):
    """Standard deviation of fn(resampled draft indices) over bootstrap samples."""
    rng = np.random.default_rng(seed)
    return float(np.std([fn(rng.integers(0, n, n)) for _ in range(samples)]))


# --- Report -------------------------------------------------------------------


def _cell(pair):
    return "–" if pair is None else f"{pair[0]:.1f} / {pair[1]:.1f}"


def pick_table(runs):
    base = [d for d in flat(runs, "base") if d["picks"]]
    head = [d for d in flat(runs, "head") if d["picks"]]
    if not base:
        return "No picks scored by both advisors."
    rows = [("base", base, 2), ("head", head, 2), ("highest GIH WR", head, 4)]
    lines = [
        "Cells are top-1 % / top-3 %: how often the card the drafter took was the "
        "advisor's first choice, or among its first three.",
        "",
        "| advisor | " + " | ".join(c[0] for c in PICK_COLUMNS) + " |",
        "|---|" + "---|" * len(PICK_COLUMNS),
    ]
    for name, drafts, field in rows:
        cells = [_cell(agreement(drafts, c, field)) for c in PICK_COLUMNS]
        lines.append(f"| {name} | " + " | ".join(cells) + " |")

    b, h = top1_per_draft(base), top1_per_draft(head)

    def diff(idx):
        return 100 * (
            h[idx, 0].sum() / h[idx, 1].sum() - b[idx, 0].sum() / b[idx, 1].sum()
        )

    all_idx = np.arange(len(base))
    lines += [
        "",
        f"Top-1, head minus base: **{diff(all_idx):+.1f} points** "
        f"(paired bootstrap SE {bootstrap(diff, len(base)):.1f}).",
    ]
    return "\n".join(lines)


def wins_table(runs):
    """Event wins against how closely drafters followed each advisor, and against deck score."""
    sets = [code for code in sorted(runs["base"]) for _ in runs["base"][code]]
    base, head = flat(runs, "base"), flat(runs, "head")
    keep = [
        i
        for i, (b, h) in enumerate(zip(base, head))
        if is_complete(b) and b["picks"] and h["picks"]
        and b["deck_score"] is not None and h["deck_score"] is not None
        and b["pool_gihwr"] is not None
    ]
    if len(keep) < 100:
        return "Fewer than 100 complete events; no win statistics."
    sets = [sets[i] for i in keep]
    base, head = [base[i] for i in keep], [head[i] for i in keep]
    wins = np.array([d["wins"] for d in base])
    ctrl = controls(base, sets)

    def per_draft(drafts, of_pick):
        """Each draft's mean of of_pick over its picks."""
        return np.array([np.mean([of_pick(p) for p in d["picks"]]) for d in drafts])

    def regret(p):
        return p[3]

    def rank(p):
        return p[2]

    def missed(p):
        return float(p[2] != 0)

    columns = {
        "regret: base": per_draft(base, regret),
        "regret: head": per_draft(head, regret),
        "rank: base": per_draft(base, rank),
        "rank: head": per_draft(head, rank),
        "missed top: base": per_draft(base, missed),
        "missed top: head": per_draft(head, missed),
        "deck score: base": within_set(np.array([d["deck_score"] for d in base]), sets),
        "deck score: head": within_set(np.array([d["deck_score"] for d in head]), sets),
        "pool GIH WR": within_set(np.array([d["pool_gihwr"] for d in base]), sets),
    }

    def slope(name, idx=slice(None)):
        return wins_slope(columns[name][idx], wins[idx], ctrl[idx])

    def estimate(value):
        return f"{value:+.3f}" if np.isfinite(value) else "–"

    def row(title, what, better):
        b, h = slope(f"{what}: base"), slope(f"{what}: head")
        delta = "–"
        if np.isfinite(b) and np.isfinite(h):
            se = bootstrap(
                lambda i: slope(f"{what}: head", i) - slope(f"{what}: base", i), len(wins)
            )
            precision = f"{se:.3f}" if np.isfinite(se) else "–"
            delta = f"**{h - b:+.3f}** ({precision})"
        return f"| {title} | {estimate(b)} | {estimate(h)} | {delta} | {better} |"

    return "\n".join(
        [
            f"{len(wins)} complete events. Δevent wins per +1 SD of each measure, controlling "
            "for set and the drafter's win rate and games buckets. Differences have paired "
            "bootstrap SEs.",
            "",
            "| measure | base | head | head minus base (SE) | better is |",
            "|---|---|---|---|---|",
            row(
                "regret: how far the drafter's picks fell below the advisor's top choice",
                "regret",
                "more negative",
            ),
            row(
                "rank regret: how many cards the advisor ranked above the drafter's pick",
                "rank",
                "more negative",
            ),
            row(
                "missed top: the share of picks that weren't the advisor's top choice",
                "missed top",
                "more negative",
            ),
            row("final pool's deck score (within set)", "deck score", "more positive"),
            f"| pool GIH WR, a yardstick (within set) | {estimate(slope('pool GIH WR'))} | | | |",
        ]
    )


def per_set_table(runs):
    lines = [
        "| set | drafts | top-1 base | top-1 head | head minus base |",
        "|---|---|---|---|---|",
    ]
    for code in sorted(runs["base"]):
        b = agreement(list(runs["base"][code].values()), PICK_COLUMNS[0])
        h = agreement(list(runs["head"][code].values()), PICK_COLUMNS[0])
        if b and h:
            lines.append(
                f"| {code} | {len(runs['base'][code])} | {b[0]:.1f} | {h[0]:.1f} | {h[0] - b[0]:+.1f} |"
            )
    return "\n".join(lines)


def sim_table(runs):
    """Simulated drafts (replay.py --simulate): the deck win rate each advisor
    reaches drafting the packs itself, or None if the replays didn't simulate.

    The head's deck is graded by the base's deck score where the base judged it
    (replay.py --judge), and by the head's own otherwise; see judged."""
    lines = [
        "| set | drafts | base | head | head minus base (SE) |",
        "|---|---|---|---|---|",
    ]
    means, ses = [], []
    for code in sorted(runs["base"]):
        pairs = [
            (b["sim"]["win"], b["sim"].get("head_win", runs["head"][code][i]["sim"]["win"]))
            for i, b in runs["base"][code].items()
            if b.get("sim") and runs["head"][code][i].get("sim")
        ]
        if len(pairs) < 2:
            continue
        base, head = np.array(pairs).T
        diff = head - base
        se = diff.std(ddof=1) / np.sqrt(len(diff))
        means.append(diff.mean())
        ses.append(se)
        lines.append(
            f"| {code} | {len(diff)} | {base.mean():.2f} | {head.mean():.2f} | {diff.mean():+.3f} ({se:.3f}) |"
        )
    if not means:
        return None
    # Each set counts equally.
    mean, se = np.mean(means), np.sqrt(np.sum(np.square(ses))) / len(ses)
    lines.append(f"| **all sets, equal weight** | | | | **{mean:+.3f} ({se:.3f})** |")
    return "\n".join(lines)


def judged(runs):
    """Whether the base graded every simulated deck of the head."""
    sims = [
        b["sim"]
        for code, drafts in runs["base"].items()
        for i, b in drafts.items()
        if b.get("sim") and runs["head"][code][i].get("sim")
    ]
    return all("head_win" in s for s in sims)


def report(runs):
    parts = [
        "## Picks",
        pick_table(runs),
        "## Event wins",
        wins_table(runs),
        "## Top-1 by set (all drafters)",
        per_set_table(runs),
    ]
    sims = sim_table(runs)
    if sims:
        parts += [
            "## Simulated drafts: Suggest Deck's deck as a win rate (%)",
            "Each advisor drafts the drafter's packs itself (simulate.py), then the "
            "deck score of Suggest Deck's first deck becomes an expected game win rate. "
            + (
                "The base's deck score grades both advisors' decks."
                if judged(runs)
                else "**Each advisor's own deck score grades its deck** (the base "
                "replay had no `--judge`), so a head that changes the deck score or "
                "its win-rate constants isn't comparable here."
            ),
            sims,
        ]
    return "\n\n".join(parts)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("results", nargs="+", help="replay.py results, base and head")
    args = parser.parse_args(argv)
    runs = load(args.results)
    if not runs["base"] or any(
        not any(draft["picks"] for draft in drafts.values())
        for drafts in runs["base"].values()
    ):
        parser.error("each set needs at least one scored pick shared by base and head")
    print(report(runs))


if __name__ == "__main__":
    main()
