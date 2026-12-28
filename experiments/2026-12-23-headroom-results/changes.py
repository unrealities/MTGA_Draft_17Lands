"""Facts of headroom A's simulated decks, read as the drafters' decks are.

    python changes.py --sims sims/ --set HOB --prep prep/HOB --src APP --out changes/HOB.npz

For every head, one row a draft: the facts of the head's deck and of the base
deck for the same packs. The facts come from facts.py's own measure(), on the
half of the ratings the advisor didn't draft with.
"""

import argparse
import glob
import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
DIS = os.path.join(HERE, "..", "2026-12-20-judge-disagreement")
sys.path[:0] = [DIS, os.path.join(HERE, "..", "2026-12-17-measurement")]
import facts as F  # noqa: E402
from grade import named  # noqa: E402

HEADS = ("c-value-2", "c-value", "gihwr-only")
CLEAN = 2  # the advisor drafts on half A (1), so its decks are read on half B


def decks(folder, code, head):
    """{draft id: (cards, pool size) or None if no Suggest Deck deck}, for the drafts
    that could be simulated. Those with too few recorded picks never were, in any head."""
    out = {}
    for path in sorted(glob.glob(os.path.join(folder, "**", f"{code}-{head}-[0-9].json"), recursive=True)):
        with open(path, encoding="utf-8") as f:
            for d in json.load(f)["drafts"]:
                sim = d["sim"]
                if not sim:
                    continue
                ok = (sim.get("full") or {}).get("entry")
                out[d["id"]] = (named(sim["cards"]), sim["pool_size"]) if ok else None
    return out


def measure(deck):
    """facts.measure for a simulated deck, always on the clean half."""
    if deck is None:
        return None
    cards, pool = deck
    half, F.half = F.half, lambda _: 3 - CLEAN
    try:
        got = F.measure({"id": "sim:0", "deck": cards, "pool": pool})
    finally:
        F.half = half
    return None if isinstance(got, str) else got


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for k in ("--sims", "--set", "--prep", "--src", "--out"):
        ap.add_argument(k, required=True)
    args = ap.parse_args(argv)
    F.start(args.src, args.prep)
    base = decks(args.sims, args.set, "base")
    read = {i: measure(d) for i, d in base.items()}
    out = {"names": np.array(F.FACTS), "drafts": np.array(len(base))}
    for h in HEADS:
        mine = decks(args.sims, args.set, h)
        if sorted(mine) != sorted(base):
            raise SystemExit(f"{args.set} {h}: not the base's drafts")
        pairs = [(measure(mine[i]), read[i]) for i in sorted(base)]
        pairs = [p for p in pairs if p[0] is not None and p[1] is not None]
        if len(pairs) < 0.98 * len(base):
            raise SystemExit(f"{args.set} {h}: only {len(pairs)} of {len(base)} drafts have both decks")
        out[f"{h} head"], out[f"{h} base"] = (np.array(x) for x in zip(*pairs))
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    np.savez_compressed(args.out, **out)
    print(f"{args.set}: {len(base)} drafts")


if __name__ == "__main__":
    main()
