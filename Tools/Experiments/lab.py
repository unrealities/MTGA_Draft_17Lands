"""Build every arm's deck for the same drafts or pools, then grade them all alike.

    PYTHONHASHSEED=0 python Tools/Experiments/lab.py build --experiment my_experiment.py \
        --units pools.json.gz --ratings ratings_a.json.gz ratings_b.json.gz --set SNC --out built.json.gz
    python Tools/Experiments/lab.py grade --built built.json.gz \
        --ratings ratings_a.json.gz ratings_b.json.gz --judges C C+ --out graded/SNC.json.gz

--ratings are the two halves from ratings.py. A unit is built on the half its own
draft is in and graded on the other, so a deck isn't rated up for the same luck it
was picked by. The two files of early.py have an order instead: every unit is built on the
early one and graded on the late one. Two copies of the app: build each with its own --src and --arms, and
give both files to one grade.
"""

import argparse
import copy
import gzip
import hashlib
import json
import os
import sys
import time
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
for tool in ("AdvisorReplay", "DeckScoreFit", "Experiments"):
    sys.path.insert(0, os.path.join(HERE, "..", tool))
import experiment as ex  # noqa: E402
import replay  # noqa: E402
import simulate  # noqa: E402
from ratings import DumpNames, half  # noqa: E402

CAST = ("cast_t2", "cast_t3", "cast_t4", "color_screw_t3")
HANDS = 10000
HALVES, EARLY_LATE = "halves", "early, then late"


def read(path):
    with gzip.open(path, "rt", encoding="utf-8") as f:
        return json.load(f)


def write(path, data):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with gzip.open(path, "wt", encoding="utf-8") as f:
        json.dump(data, f)


def digest(path):
    """A short name for a ratings file's contents (not its gzip header)."""
    with gzip.open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()[:16]


def rating_hashes(paths):
    hashes = [digest(p) for p in paths]
    if hashes[0] == hashes[1]:
        raise SystemExit("--ratings must be two distinct files, from ratings.py or early.py")
    return hashes


def rating_order(paths, unit_ids=()):
    """Check that early.py's pair belongs together and excludes every draft in this shard."""
    parts = [read(p).get("meta", {}).get("early.py") for p in paths]
    if parts == [None, None]:
        return HALVES
    names = [p.pop("part", None) if isinstance(p, dict) else None for p in parts]
    if names != ["early", "late"] or parts[0] != parts[1]:
        raise SystemExit("--ratings must be the early and the late file of one early.py run, in that order")
    excluded = parts[0].get("excluded")
    if not parts[0].get("run") or not isinstance(excluded, list):
        raise SystemExit("these ratings lack run or exclusion data: rerun early.py and rebuild the decks")
    missing = {i.split(":", 1)[0] for i in unit_ids}.difference(excluded)
    if missing:
        raise SystemExit(f"early.py did not exclude draft {min(missing)}: rerun early.py with all units")
    return EARLY_LATE


def built_on(unit_id, order):
    """1 or 2: the ratings file a unit's decks are built on. The other one grades them."""
    return 1 if order == EARLY_LATE else half(unit_id)


def judge_hashes(judges):
    """Record what actually graded the decks, even when a model keeps its name."""
    hashes = {}
    for j in judges:
        if j.name in hashes or j.name in CAST:
            raise SystemExit(f"duplicate grade name: {j.name}")
        if hasattr(j, "scorer"):
            with open(j.scorer.__file__, encoding="utf-8") as f:
                content = f.read()
        else:
            content = json.dumps(j.spec, sort_keys=True)
        hashes[j.name] = hashlib.sha256(content.encode()).hexdigest()
    return hashes


def named(cards):
    """{name: copies} of card dicts."""
    out = Counter()
    for c in cards:
        out[c["name"]] += c.get("count", 1)
    return dict(sorted(out.items()))


class App(replay.App):
    """One rating half of the app: what a variant's call gets."""

    def __init__(self, dataset_path):
        import features

        super().__init__(dataset_path)
        self.reader = features.App(dataset_path)
        self.full_names = DumpNames(self.full_names)

    def builds(self, pool):
        """Every deck Suggest Deck makes for the pool, shown or not: its variant data,
        with "rating", "deck_cards" and "label_prefix"."""
        made = []
        self.deck_builder.clear_deck_cache()
        self.deck_builder.suggest_deck(pool, self.metrics, None, "PremierDraft",
                                       progress_callback=lambda u: made.append(u["variant_data"]) if "variant_data" in u else None)
        return made

    def build(self, pool):
        """The first deck Suggest Deck shows, or the best quick build if it shows none."""
        return simulate.first_deck(self, pool)[1]

    def facts(self, deck, pool_size):
        """judges.deck_facts of a deck on this half, for a variant that picks by a judge."""
        from judges import deck_facts

        return deck_facts(self.reader, named(deck), pool_size)


def forget(app):
    """Drop what the app remembers by cards alone: another variant's values."""
    app.deck_builder.clear_deck_cache()
    if hasattr(app.DraftAdvisor, "_deck_value_memo"):
        app.DraftAdvisor._deck_value_memo = (None, None, None)


class Drafter:
    """The app as simulate.py drafts with it, with a variant's advice."""

    def __init__(self, app, variant):
        self.app, self.variant = app, variant

    def __getattr__(self, name):
        return getattr(self.app, name)

    def advise(self, pack, pool, pack_no, pick_no):
        if self.variant.call:
            return self.variant.call(self.app, copy.deepcopy(pack), copy.deepcopy(pool), pack_no, pick_no)
        return self.app.advise(pack, pool, pack_no, pick_no)


def build_unit(app, unit, arms, on, counts):
    """{arm: {"cards", "pool"}} for one draft or pool, or why it was left out."""
    pools, decks = {}, {}
    for arm in arms:
        key = id(arm.draft)
        if key not in pools:
            if on == "drafts":
                forget(app)
                with ex.applied(arm.draft.settings):
                    pools[key] = simulate.draft_pool(Drafter(app, arm.draft), unit, counts)
            else:
                pools[key] = app.cards([n for n, k in unit["pool"].items() for _ in range(k)])
                if len(pools[key]) != sum(unit["pool"].values()):
                    return "a pool card has no data"
        pool = pools[key]
        if pool is None:
            return "the draft can't be simulated"
        # Cards belong to the dataset and the pool may be shared across arms.
        original = named(pool)
        forget(app)
        with ex.applied(arm.deck.settings):
            deck = arm.deck.call(app, copy.deepcopy(pool)) if arm.deck.call else app.build(pool)
        if not deck:
            return "no deck"
        decks[arm.name] = {"cards": named(deck), "pool": original}
    forget(app)
    return decks


def build(args):
    sys.path.insert(0, os.path.abspath(args.src))
    e = ex.load(args.experiment)
    arms = [a for a in e.arms if not args.arms or a.name in args.arms]
    if args.arms and len(arms) != len(args.arms):
        raise SystemExit(f"unknown arm in {args.arms}; the experiment has {[a.name for a in e.arms]}")
    units = read(args.units)
    if args.limit:
        units = units[: args.limit]
    ratings = rating_hashes(args.ratings)
    order = rating_order(args.ratings, (u["id"] for u in units))
    apps = {h: App(path) for h, path in zip((1, 2), args.ratings)}
    out, left_out, counts, start = {}, Counter(), Counter(), time.time()
    for u in units:
        decks = build_unit(apps[built_on(u["id"], order)], u, arms, e.on, counts)
        if isinstance(decks, str):
            left_out[decks] += 1
        elif u["id"] in out:
            raise SystemExit(f"{u['id']} is in the units twice")
        else:
            out[u["id"]] = decks
    write(args.out, {"set": args.set, "sampled": len(units), "left_out": dict(left_out),
                     "ratings": ratings, "order": order, "simulation": dict(counts),
                     "unmatched": dict((apps[1].unmatched + apps[2].unmatched).most_common(10)), "units": out})
    print(f"{args.set}: {len(out)} of {len(units)} units, arms {[a.name for a in arms]}, "
          f"{time.time() - start:.0f}s, left out {dict(left_out)}")


def merged(files):
    """The built files of one sample as one, each with its own arms."""
    first = files[0]
    for f in files[1:]:
        for key in ("set", "sampled", "ratings", "order"):
            if f.get(key) != first.get(key):
                raise SystemExit(f"these builds don't belong together: {key} is {first.get(key)} and {f.get(key)}")
    ids = [i for i in first["units"] if all(i in f["units"] for f in files)]
    units = {}
    for i in ids:
        units[i] = {}
        for f in files:
            if set(units[i]) & set(f["units"][i]):
                raise SystemExit("an arm is in two of the builds")
            units[i].update(f["units"][i])
    return {**first, "units": units, "left_out": {"in one or more of the builds": first["sampled"] - len(ids)}
            if len(files) > 1 else first["left_out"]}


def grade(args):
    sys.path.insert(0, os.path.abspath(args.src))
    import features
    from judges import DeckScore, Judge, deck_facts

    built = merged([read(p) for p in args.built])
    if rating_hashes(args.ratings) != built["ratings"]:
        raise SystemExit("--ratings aren't the two files the decks were built on, in the same order")
    order = rating_order(args.ratings, built["units"])
    if built.get("order", HALVES) != order:
        raise SystemExit("these decks were built before lab.py kept early.py's order: build them again")
    apps = {h: features.App(path) for h, path in zip((1, 2), args.ratings)}
    judges = [DeckScore(apps[1].scorer)] + [Judge(j) for j in args.judges]
    hashes = judge_hashes(judges)
    if args.cast:
        from src.advisor.simulator import simulate_deck
    rows, facts, memo = [], [], {}
    for i, decks in built["units"].items():
        app = apps[3 - built_on(i, order)]
        same = len({json.dumps(d["cards"], sort_keys=True) for d in decks.values()}) == 1
        for d in decks.values():
            size = sum(d["pool"].values())
            key = (built_on(i, order), size, json.dumps(d["cards"], sort_keys=True))
            if key not in memo:
                memo[key] = [deck_facts(app, d["cards"], size), None]
            if args.cast and not same and memo[key][1] is None:
                stats = simulate_deck(app.deck(d["cards"]), iterations=HANDS) or {}
                memo[key][1] = {k: float(stats[k]) for k in CAST if k in stats}
            d["grades"] = dict(memo[key][1] or {}) if not same else {}
            if memo[key][0] is not None:
                rows.append(d)
                facts.append(memo[key][0])
    for j in judges:
        for d, win in zip(rows, j.win(facts) if facts else []):
            d["grades"][j.name] = round(float(win), 5)
    write(args.out, {**built, "judges": [j.name for j in judges], "judge_hashes": hashes, "cast": args.cast})
    print(f"{built['set']}: {len(rows)} decks graded by {[j.name for j in judges]}{' and cast' if args.cast else ''}")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build", help="build every arm's decks")
    b.add_argument("--experiment", required=True, help="The experiment file")
    b.add_argument("--units", required=True, help="From pools.py, or drafts from AdvisorReplay/sample.py")
    b.add_argument("--set", required=True)
    b.add_argument("--arms", nargs="*", default=[], help="Only these arms (default: all)")
    b.add_argument("--limit", type=int, default=0, help="Only the first N units")
    g = sub.add_parser("grade", help="grade every built deck on the other ratings file")
    g.add_argument("--built", nargs="+", required=True)
    g.add_argument("--judges", nargs="*", default=["C", "C+"], help="Names in judges/, or judge files")
    g.add_argument("--cast", action="store_true", help="Also run the mana simulator where the arms' decks differ")
    for p in (b, g):
        p.add_argument("--src", default=".", help="Folder holding the app's src/")
        p.add_argument("--ratings", nargs=2, required=True, metavar=("A", "B"), help="From ratings.py, or early.py's early and late files")
        p.add_argument("--out", required=True)
    args = ap.parse_args(argv)
    {"build": build, "grade": grade}[args.cmd](args)


if __name__ == "__main__":
    main()
