"""Each draft both ways for one app copy: the advisor scores the drafter's own
picks (Tools/AdvisorReplay/replay.py), then drafts the packs itself and builds
a whole deck (../2026-12-17-measurement/sim_full.py).

    python sim_replay.py --src COPY --drafts drafts.json.gz --dataset ratings_a.json.gz \
        --set FDN --label c-value --first 0 --limit 125 --out out/flat-0.json

Adds to replay.py's output: each pick's top card as a sixth field, and "off",
a count of what was off-color from pack 2 on, against the advisor's own two
main colors at that pick (which no head changes), and "c_deck", the Suggest
Deck entry judge C would take from the advisor's own draft. For "off":
- replay / sim: the top card on the drafter's picks / on the advisor's own draft;
- 1 / 2+: off-color pips; "2+ unfixed": 2+ with fewer than two fixing cards,
  the cards 4.36's double-pip rule marks.
"""

import argparse
import gzip
import json
import os
import sys
import time
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "2026-12-17-measurement"))
import sim_full  # noqa: E402  (puts Tools/AdvisorReplay on the path)
import replay  # noqa: E402
import simulate  # noqa: E402

import c_value  # noqa: E402

CHOICE = {}


def first_deck(app, pool):
    """sim_full's first deck, noting the Suggest Deck entry judge C rates highest
    on the advisor's own ratings, too."""
    how, deck = sim_full.first_deck(app, pool)
    CHOICE.clear()
    entries = list(app.suggest(pool).values())
    if entries:
        best = max(entries, key=lambda e: c_value.points(e["deck_cards"], e["rating"], app.metrics))
        CHOICE.update(cards=[simulate.packed(c) for c in best["deck_cards"]], pool_size=len(pool),
                      full={"entry": {"rating": round(float(best["rating"]), 4), "colors": list(best["colors"])}})
    return how, deck


simulate.first_deck = first_deck


class Watch:
    """Wraps app.advise to note the top card of every pick it is asked about."""

    def __init__(self, app):
        from src.mana_cost import off_color_requirements

        self.app, self.need, self.advise = app, off_color_requirements, app.advise
        self.phase, self.tops, self.off = "", {}, Counter()
        app.advise = self

    def start(self, phase):
        self.phase, self.tops = phase, {}

    def __call__(self, pack, pool, pack_no, pick_no):
        scores = self.advise(pack, pool, pack_no, pick_no)
        if not scores:
            return scores
        top = sorted(scores, key=lambda n: -scores[n])[0]  # as simulate.py takes it
        self.tops[(pack_no, pick_no)] = top
        if pack_no > 1:
            card = next(c for c in pack if c["name"].strip() == top)
            advisor = self.app.DraftAdvisor(self.app.metrics, pool)
            off = self.need(card, advisor.main_colors[:2])
            pips = len(off) if card.get("mana_cost") else min(1, len(off))
            self.off[f"{self.phase} picks"] += 1
            if pips:
                self.off[f"{self.phase} {'2+' if pips > 1 else '1'}"] += 1
            if pips > 1 and advisor.pool_metrics["fixing_count"] < 2:
                self.off[f"{self.phase} 2+ unfixed"] += 1
        return scores


def run(app, watch, draft, skipped, counts):
    watch.off = Counter()
    watch.start("replay")
    out = replay.replay_draft(app, draft, skipped)
    for p in out["picks"]:
        p.append(watch.tops[(p[0], p[1])])
    watch.start("sim")
    CHOICE.clear()
    out["sim"] = sim_full.run(app, draft, counts)
    out["c_deck"] = dict(CHOICE) if out["sim"] else None
    out["off"] = dict(watch.off)
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for name in ("--src", "--drafts", "--dataset", "--set", "--label", "--out"):
        ap.add_argument(name, required=True)
    ap.add_argument("--first", type=int, default=0)
    ap.add_argument("--limit", type=int, required=True)
    args = ap.parse_args(argv)

    sys.path.insert(0, os.path.abspath(args.src))
    app = replay.App(args.dataset)
    watch = Watch(app)
    with gzip.open(args.drafts, "rt", encoding="utf-8") as f:
        drafts = json.load(f)[args.first:args.first + args.limit]
    skipped, counts, start = Counter(), Counter(), time.time()
    results = [run(app, watch, d, skipped, counts) for d in drafts]
    seconds = time.time() - start
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump({"set": args.set, "label": args.label, "seconds": round(seconds), "skipped": dict(skipped),
                   "simulation": dict(counts), "unmatched": dict(app.unmatched.most_common(10)),
                   "drafts": results}, f)
    print(f"{args.set} {args.label} {args.first}+{len(drafts)}: {seconds:.0f}s, {dict(counts)}")


if __name__ == "__main__":
    main()
