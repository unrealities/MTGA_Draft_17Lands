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


class DumpNames(dict):
    """Dump names to dataset names. Some dumps lose accented letters to "?" ("Bespoke
    B?"): such a name means the one dataset name it fits."""

    def get(self, name, default=None):
        if name not in self and "?" in name:
            fits = [n for n in self if len(n) == len(name) and all(a in (b, "?") for a, b in zip(name, n))]
            name = fits[0] if len(fits) == 1 else name
        return super().get(name, default)


def half(unit_id):
    """1 or 2: the half a draft's games are in. Takes a draft ID or draft:build."""
    return 1 + deck_hash(unit_id.split(":", 1)[0], SALT) % 2


def dataset_names(counts, data):
    """The counts of read_games, under the dataset's front-face names (in place)."""
    # holdout.rebuilt looks up front faces, including their accents.
    faces = (card["name"].split(" // ")[0] for card in data["card_ratings"].values())
    names = DumpNames((face, face) for face in faces)
    for cards in counts.values():
        for raw in list(cards):
            name = names.get(raw, raw)
            if name != raw:
                moved = cards.pop(raw)
                if name in cards:
                    moved = [x + y for x, y in zip(cards[name], moved)]
                cards[name] = moved
    return counts


def halves(lines, data):
    """The two datasets, from the dump's lines."""
    _, folds = read_games(lines, set(), fold_of=lambda key: half(key) - 1, copies=True)
    folds = [dataset_names(fold, data) for fold in folds[:2]]
    whole = holdout.merged(*folds)
    return [holdout.rebuilt(data, fold, whole) for fold in folds]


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
