"""Sample real pools from a 17Lands game dump.

    python Tools/Experiments/pools.py --games games.csv.gz --n 10000 --salt my-test-1 \
        --used old_pools.json.gz --out pools.json.gz

A pool is one draft: every card in the deck and sideboard of the draft's first
build in the dump, basics left out. Drafts are taken by a hash of their ID, so a
sample is repeatable and a new --salt gives another one. Left out: the drafts in
--used (give every earlier sample you have looked at) and, unless --any-draft,
the judges' training sample. If the dump has changed, give the original dump
with --training-games to reproduce that sample. Standard library only.
"""

import argparse
import csv
import gzip
import heapq
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "DeckScoreFit"))
from decks import deck_hash  # noqa: E402

BASICS = {"Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes"}
JUDGES_N, JUDGES_SALT = 60000, "meas1"  # decks a set the judges were fitted on


def rows(path):
    """(header, iterator of (draft ID, build, line)) of a dump."""
    f = gzip.open(path, "rt", encoding="utf-8", newline="")
    header = next(csv.reader([next(f)]))
    draft, build = header.index("draft_id"), header.index("build_index")

    def lines():
        with f:
            for line in f:
                start = line.split(",", max(draft, build) + 1)
                if '"' in "".join(start[:-1]):
                    start = next(csv.reader([line]))
                yield start[draft], int(start[build]), line

    return header, lines()


def judges_drafts(path, n=JUDGES_N, salt=JUDGES_SALT):
    """Drafts with one of the n decks of lowest hash in the supplied dump."""
    _, lines = rows(path)
    decks = {f"{draft}:{build}" for draft, build, _ in lines}
    return {k.rsplit(":", 1)[0] for k in heapq.nsmallest(n, decks, key=lambda k: deck_hash(k, salt))}


def expansion(path):
    """17Lands publishes one game dump per expansion."""
    with gzip.open(path, "rt", encoding="utf-8", newline="") as f:
        first = next(csv.DictReader(f), {})
    if not first.get("expansion"):
        raise SystemExit(f"cannot read an expansion from {path}")
    return first["expansion"]


def training_drafts(games, training_games):
    code = expansion(games)
    if training_games:
        original = expansion(training_games)
        if original != code:
            raise SystemExit(f"--training-games is for {original}, but --games is for {code}")
    trained = set()
    for judge in ("C", "C+"):
        with open(os.path.join(HERE, "judges", f"{judge}.json"), encoding="utf-8") as f:
            trained.update(json.load(f)["provenance"]["training"]["sets"])
    if code not in trained:
        return set()
    if not training_games:
        print(f"Warning: excluding training drafts assumes --games matches the original {code} dump. "
              "If it changed, supply the original with --training-games.", file=sys.stderr)
    return judges_drafts(training_games or games)


def sample(path, n, salt, skip=frozenset()):
    """The n pools of lowest draft hash, in that order."""
    header, lines = rows(path)
    cards = [(i, c.split("_", 1)[1]) for i, c in enumerate(header)
             if c.startswith(("deck_", "sideboard_")) and c.split("_", 1)[1] not in BASICS]
    heap, kept, priority = [], {}, {}
    for draft, build, line in lines:
        if draft in skip:
            continue
        if draft in kept:
            if build >= kept[draft][0]:
                continue
        else:
            h = priority.get(draft)
            if h is None:
                h = priority[draft] = deck_hash(draft, salt)
            if len(heap) < n:
                heapq.heappush(heap, (-h, draft))
            elif h < -heap[0][0]:
                del kept[heapq.heapreplace(heap, (-h, draft))[1]]
            else:
                continue
        fields = next(csv.reader([line])) if '"' in line else line.rstrip("\r\n").split(",")
        pool = {}
        for i, name in cards:
            # Some dumps write counts as "1.0".
            if fields[i] and (k := int(float(fields[i]))):
                pool[name] = pool.get(name, 0) + k
        kept[draft] = (build, pool)
    return [{"id": d, "pool": dict(sorted(kept[d][1].items()))} for d in sorted(kept, key=priority.get)]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--games", required=True, help="17Lands game dump (.csv.gz)")
    ap.add_argument("--n", type=int, required=True)
    ap.add_argument("--salt", required=True, help="Names the sample")
    ap.add_argument("--used", nargs="*", default=[], help="Earlier samples (pools.py outputs) to leave out")
    training = ap.add_mutually_exclusive_group()
    training.add_argument("--any-draft", action="store_true", help="Also take drafts the judges were fitted on")
    training.add_argument("--training-games", help="Original game dump used to sample the judges' decks (.csv.gz)")
    ap.add_argument("--out", required=True)
    args = ap.parse_args(argv)
    skip = set() if args.any_draft else training_drafts(args.games, args.training_games)
    fitted = len(skip)
    for path in args.used:
        with gzip.open(path, "rt", encoding="utf-8") as f:
            skip |= {p["id"] for p in json.load(f)}
    pools = sample(args.games, args.n, args.salt, skip)
    if len(pools) < args.n:
        raise SystemExit(f"only {len(pools)} unused drafts left, {args.n} asked for")
    with gzip.open(args.out, "wt", encoding="utf-8") as f:
        json.dump(pools, f)
    print(f"{len(pools)} pools; excluded {fitted} training draft IDs and {len(skip) - fitted} used before")


if __name__ == "__main__":
    main()
