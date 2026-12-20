"""Two independent halves of a set's card ratings, from its 17Lands game dump.

    python Tools/Experiments/ratings.py --games games.csv.gz --dataset dataset.json.gz \
        --out ratings_a.json.gz ratings_b.json.gz

Every draft's games go to one half by a hash of its ID. Each output is the app's
dataset with win rates from its half alone, for the same cards (holdout.py). The
app builds on one half and the judges grade on the other: on one set of ratings,
the deck picked as best is also the one whose cards were luckiest in it.
"""

import argparse
import gzip
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
for tool in ("AdvisorReplay", "DeckScoreFit"):
    sys.path.insert(0, os.path.join(HERE, "..", tool))
import holdout  # noqa: E402
from decks import deck_hash  # noqa: E402
from games import read_games  # noqa: E402

SALT = "p3fold"  # the judges' own training used this split


def half(unit_id):
    """1 or 2: the half a draft's games are in. Takes a draft ID or draft:build."""
    return 1 + deck_hash(unit_id.split(":", 1)[0], SALT) % 2


def halves(lines, data):
    """The two datasets, from the dump's lines."""
    _, folds = read_games(lines, set(), fold_of=lambda key: half(key) - 1, copies=True)
    whole = holdout.merged(folds[0], folds[1])
    return [holdout.rebuilt(data, folds[i], whole) for i in (0, 1)]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--games", required=True, help="17Lands game dump (.csv.gz)")
    ap.add_argument("--dataset", required=True, help="The app's dataset for the set (.json.gz)")
    ap.add_argument("--out", nargs=2, required=True, metavar=("A", "B"))
    args = ap.parse_args(argv)
    with gzip.open(args.dataset, "rt", encoding="utf-8") as f:
        data = json.load(f)
    with gzip.open(args.games, "rt", encoding="utf-8", newline="") as f:
        made = halves(f, data)
    for path, d in zip(args.out, made):
        with gzip.open(path, "wt", encoding="utf-8") as f:
            json.dump(d, f)


if __name__ == "__main__":
    main()
