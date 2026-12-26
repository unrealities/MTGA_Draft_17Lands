"""A set's card ratings after its first days, and later games' ratings to grade with.

    python Tools/Experiments/early.py --games games.csv.gz --picks draft.csv.gz \
        --dataset dataset.json.gz --units units.json.gz --day 2 --out early.json.gz late.json.gz

Day 1 is the first with 1,000 games in the dump. The early dataset has the win
rates and average picks of days 1 to --day; the late one has the win rates of the
games and the average picks after day 14. As 17Lands does, the early one rates a card, overall or in a
pair, from 500 copies in hand; the late one does if all days together have 500. The
drafts in --units (from sample.py or pools.py) are left out of both. Every other field is
the app's dataset's. Each file says which one it is, so lab.py builds on the early one and
grades on the late one.
"""

import argparse
import copy
import csv
import gzip
import hashlib
import json
from collections import Counter
from datetime import date

from ratings import DumpNames, dataset_names, holdout, read_games

START_GAMES = 1000
LATE_FROM = 15


def columns(header, *names):
    header = header.rstrip("\r\n").split(",")
    return [header.index(name) for name in names]


def date_column(header):
    # DMU, NEO and SNC have no game time: a game counts on its draft's day.
    return columns(header, "game_time" if "game_time" in header.split(",") else "draft_time")[0]


def day_of(line, i, start):
    return (date.fromisoformat(line.split(",", i + 1)[i][:10]) - start).days + 1


def first_day(lines):
    lines = iter(lines)
    i = date_column(next(lines))
    games = Counter(line.split(",", i + 1)[i][:10] for line in lines)
    busy = [day for day, n in games.items() if n >= START_GAMES]
    if not busy:
        raise SystemExit(f"no day has {START_GAMES} games")
    return date.fromisoformat(min(busy))


def on_days(lines, start, first, last):
    """The header, then the games on days first to last (None: to the end)."""
    lines = iter(lines)
    header = next(lines)
    i = date_column(header)
    yield header
    for line in lines:
        day = day_of(line, i, start)
        if first <= day and (last is None or day <= last):
            yield line


def counts(lines, left_out, data):
    """{colors: {card: counts}} of the games of drafts not in left_out."""
    _, folds = read_games(lines, set(), copies=True,
                          fold_of=lambda key: int(key.rsplit(":", 1)[0] in left_out))
    return dataset_names(folds[0], data)


def average_picks(lines, left_out, start, first, last):
    """{card: average pick, from 1} over days first to last (None: to the end) of the draft dump."""
    lines = iter(lines)
    when, who, number, pick = columns(next(lines), "draft_time", "draft_id", "pick_number", "pick")
    sums = {}
    for line in lines:
        row = next(csv.reader([line])) if '"' in line else line.split(",", pick + 1)
        day = (date.fromisoformat(row[when][:10]) - start).days + 1
        if row[who] in left_out or day < first or (last is not None and day > last):
            continue
        s = sums.setdefault(row[pick], [0, 0])
        s[0] += 1
        s[1] += int(row[number]) + 1
    return {name: total / n for name, (n, total) in sums.items()}


def with_picks(data, picks):
    """The dataset with these average picks over all decks; a card with none gets 0.
    Win rates estimated from the dataset's own average picks are dropped."""
    data = copy.deepcopy(data)
    fronts = {c["name"].split(" // ")[0] for c in data["card_ratings"].values()}
    names = DumpNames((name, name) for name in fronts)
    found = {names.get(name, name): pick for name, pick in picks.items()}
    for card in data["card_ratings"].values():
        stats = card.get("deck_colors", {}).get("All Decks")
        if stats is not None:
            stats["ata"] = round(found.get(card["name"].split(" // ")[0], 0.0), 2)
            stats.pop("gihwr_estimate", None)
    return data


def read(path):
    with gzip.open(path, "rt", encoding="utf-8") as f:
        return json.load(f)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--games", required=True, help="17Lands game dump (.csv.gz)")
    ap.add_argument("--picks", required=True, help="17Lands draft dump (.csv.gz)")
    ap.add_argument("--dataset", required=True, help="The app's dataset for the set (.json.gz)")
    ap.add_argument("--units", required=True, help="The experiment's drafts or pools (.json.gz)")
    ap.add_argument("--day", type=int, required=True, choices=range(1, LATE_FROM), metavar="1-14")
    ap.add_argument("--out", nargs=2, required=True, metavar=("EARLY", "LATE"))
    args = ap.parse_args(argv)
    data, left_out = read(args.dataset), {u["id"].split(":", 1)[0] for u in read(args.units)}

    def dump(path):
        return gzip.open(path, "rt", encoding="utf-8", newline="")

    with dump(args.games) as f:
        start = first_day(f)
    parts = []
    for first, last in ((1, args.day), (args.day + 1, LATE_FROM - 1), (LATE_FROM, None)):
        with dump(args.games) as f:
            parts.append(counts(on_days(f, start, first, last), left_out, data))
    early, between, late = parts
    if not late:
        raise SystemExit("no games after day 14 to grade with")
    whole = holdout.merged(holdout.merged(early, between), late)
    made = []
    for part, rates, rated_by, days in (("early", early, early, (1, args.day)), ("late", late, whole, (LATE_FROM, None))):
        with dump(args.picks) as f:
            picks = average_picks(f, left_out, start, *days)
        made.append(with_picks(holdout.rebuilt(data, rates, rated_by), picks))
        made[-1].setdefault("meta", {})["early.py"] = {
            "part": part, "day": args.day, "start": str(start), "excluded": sorted(left_out),
        }
    # Bind the two outputs, including their exclusions, without rereading the large dumps.
    run = hashlib.sha256(json.dumps(made, sort_keys=True).encode()).hexdigest()
    for path, d in zip(args.out, made):
        d["meta"]["early.py"]["run"] = run
        with gzip.open(path, "wt", encoding="utf-8") as f:
            json.dump(d, f)
        rated = {c["name"] for c in d["card_ratings"].values()
                 if c.get("deck_colors", {}).get("All Decks", {}).get("gihwr")}
        print(f"{path}: {len(rated)} cards rated. Day 1 is {start}.")


if __name__ == "__main__":
    main()
