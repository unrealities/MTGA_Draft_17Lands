"""What a set's own game results say the arms' decks are worth (PROTOCOL.md).

    python set_read.py --src APP --set LTR --prep prep/LTR --graded graded/LTR-*.json.gz --out read/LTR.json

Two graders, each fit on the results of the half the advisor did NOT see:
- facts: every deck fact, lands included;
- names: those, the deck's two main colors and its card names.
Readings are points of game win rate, one arm's decks less another's.
"""

import argparse
import gzip
import json
import os
import sys

import numpy as np

from games_fit import (C_COLUMNS, FACT_RIDGE, KIT_JUDGES, Decks, DumpNames, colors_of,
                       half, scaled)

CARD_LEAST, COLOR_LEAST = 200, 200
CARD_GRID = (100.0, 300.0, 1000.0, 3000.0)
PAIRS = (("set-facts", "shipped"), ("set-facts", "general"), ("general", "shipped"), ("gihwr-only", "shipped"))
GRADERS = ("facts", "names")


class View:
    """A grader's columns, for drafters' and simulated decks alike."""

    def __init__(self, D, kind):
        self.kind = kind
        self.mu, self.sd = scaled(D.facts)
        parts, ridge = [(D.facts - self.mu) / self.sd], [np.full(len(D.names), FACT_RIDGE)]
        if kind == "names":
            values, n = np.unique(D.colors, return_counts=True)
            self.pairs = [v for v, k in zip(values, n) if k >= COLOR_LEAST and k < n.max()]
            self.cols = np.where((D.cards > 0).sum(axis=0) >= CARD_LEAST)[0]
            parts += [self.dummies(D.colors), D.cards[:, self.cols]]
            ridge += [np.full(len(self.pairs), FACT_RIDGE), np.full(len(self.cols), -1.0)]  # -1: tuned
        self.X, self.ridge = np.column_stack(parts), np.concatenate(ridge)

    def dummies(self, colors):
        return np.array([[c == p for p in self.pairs] for c in colors], dtype=float).reshape(len(colors), len(self.pairs))

    def of(self, facts, colors, cards):
        parts = [(facts - self.mu) / self.sd]
        if self.kind == "names":
            parts += [self.dummies(colors), cards[:, self.cols]]
        return np.column_stack(parts)

    def penalty(self, D, h):
        """The ridge, with the card names' chosen on a fifth of half h's drafts."""
        if self.kind == "facts":
            return self.ridge
        inner = D.draft % 5 == 0
        best = None
        for p in CARD_GRID:
            ridge = np.where(self.ridge < 0, p, self.ridge)
            b = D.full_slopes(h, self.X, ridge, only=~inner)
            loss = D.loss(h, self.X, b, only=inner)[0].sum()
            if best is None or loss < best[0]:
                best = (loss, ridge, p)
        self.chosen = getattr(self, "chosen", []) + [best[2]]
        return best[1]


def simulated(D, apps, units, deck_facts):
    """{arm: [(facts, colors, card counts) or None a unit]}, on the ratings the advisor didn't see."""
    at = {n: j for j, n in enumerate(D.card_names)}
    out = {}
    for u, arms in units:
        app = apps[3 - half(u)]
        for arm, d in arms.items():
            f = deck_facts(app, d["cards"], sum(d["pool"].values()))
            row = np.zeros(len(at), dtype=np.float32)
            for n, k in d["cards"].items():
                j = at.get(n, at.get(n.split(" // ")[0]))
                if j is not None:
                    row[j] += k
            out.setdefault(arm, []).append(None if f is None else ([f[n] for n in D.names], colors_of(app, d["cards"]), row))
    return out


def reading(parts):
    """[points, SE] over halves. parts: (change of each unit, slopes, covariance, win rate)."""
    n = sum(len(z) for z, *_ in parts)
    total = var = 0.0
    each = []
    for z, b, V, p in parts:
        unit, m, w = 100 * p * (1 - p), z.mean(axis=0), len(z) / n
        total += w * unit * (m @ b)
        var += (w * unit) ** 2 * (m @ V @ m)
        each.append(unit * (z @ b))
    return [float(total), float(np.sqrt(var + np.concatenate(each).var(ddof=1) / n))]


def prediction(D):
    """What the set's own fit predicts beyond judge C on the other half's games:
    [1e-4 log loss a game, SE]."""
    X = D.facts[:, [D.names.index(c) for c in C_COLUMNS]]
    with open(os.path.join(KIT_JUDGES, "C.json"), encoding="utf-8") as f:
        c = json.load(f)
    part = (((X - np.array(c["mu"])) / np.array(c["sd"])) @ np.array(c["beta"]))[:, None]
    mu, sd = scaled(X)
    Z, d, games = (X - mu) / sd, [], 0
    for h in (1, 2):
        a = D.full_slopes(h, part, np.array([1e-3]))
        b = D.full_slopes(h, Z, np.full(Z.shape[1], FACT_RIDGE))
        la, n = D.loss(3 - h, part, a)
        lb, _ = D.loss(3 - h, Z, b)
        d.append(la - lb)
        games += n
    d = np.concatenate(d)
    return [float(1e4 * d.sum() / games), float(1e4 * d.std() * np.sqrt(len(d)) / games)]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for k in ("--src", "--set", "--prep", "--out"):
        ap.add_argument(k, required=True)
    ap.add_argument("--graded", nargs="+", required=True)
    ap.add_argument("--deals", type=int, default=20)
    ap.add_argument("--smoke", action="store_true", help="Deal the results at random first: shows no real reading")
    args = ap.parse_args(argv)
    sys.path.insert(0, os.path.abspath(args.src))
    import features
    from judges import deck_facts

    D = Decks(os.path.join(args.prep, "decks.npz"))
    if args.smoke:
        for h in (1, 2):
            D.cells = D.dealt(h, h)
    apps = {h: features.App(os.path.join(args.prep, f"ratings_{x}.json.gz")) for h, x in ((1, "a"), (2, "b"))}
    for a in apps.values():
        a.full_names = DumpNames(a.full_names)
    units, sampled, left_out = [], 0, 0
    for path in args.graded:
        with gzip.open(path, "rt", encoding="utf-8") as f:
            g = json.load(f)
        units += list(g["units"].items())
        sampled += g["sampled"]
        left_out += sum(g["left_out"].values())
    if len({u for u, _ in units}) != len(units):
        raise SystemExit("a draft is in two shards")
    sims = simulated(D, apps, units, deck_facts)
    ok = np.array([all(sims[a][i] is not None for a in sims) for i in range(len(units))])
    side = np.array([half(u) for u, _ in units])
    out = {"set": args.set, "smoke": args.smoke, "decks": len(D.half), "games": int(D.cells[:, [1, 3]].sum()),
           "sampled": sampled, "read": int(ok.sum()), "left_out": left_out,
           "differ": {f"{a} - {b}": sum(x[a]["cards"] != x[b]["cards"] for _, x in units) / len(units) for a, b in PAIRS},
           "judges": {f"{a} - {b}": {j: diff([x[a]["grades"][j] - x[b]["grades"][j] for (_, x), k in zip(units, ok) if k])
                                     for j in units[0][1][a]["grades"]} for a, b in PAIRS},
           "facts": {}, "readings": {}, "without players": {}, "by half": {}, "deals": {}, "prediction": prediction(D)}
    for a in sims:
        F = np.array([sims[a][i][0] for i in np.where(ok)[0]])
        out["facts"][a] = dict(zip(D.names, F.mean(axis=0).round(4).tolist()))
    for kind in GRADERS:
        v = View(D, kind)
        X = {a: v.of(*(np.array(c) for c in zip(*[sims[a][i] for i in np.where(ok)[0]]))) for a in sims}
        at = side[ok]
        ridge = {h: v.penalty(D, h) for h in (1, 2)}
        full = {h: D.fit(h, v.X, ridge[h]) for h in (1, 2)}
        bare = {h: D.fit(h, v.X, ridge[h], players=False) for h in (1, 2)}
        k = v.X.shape[1]

        def parts(fits, a, b):
            return [((X[a] - X[b])[at == u], fits[3 - u][0][:k], *fits[3 - u][1:]) for u in (1, 2)]

        name = lambda p: f"{p[0]} - {p[1]}"  # noqa: E731
        out["readings"][kind] = {name(p): reading(parts(full, *p)) for p in PAIRS}
        out["without players"][kind] = {name(p): reading(parts(bare, *p)) for p in PAIRS}
        out["by half"][kind] = {name(p): [reading([x]) for x in parts(full, *p)] for p in PAIRS}
        z = []
        for i in range(args.deals if kind == "facts" else args.deals // 4):
            for u in (1, 2):
                m = (X["set-facts"] - X["shipped"])[at == u].mean(axis=0)
                b, V, _ = D.fit(3 - u, v.X, ridge[3 - u], cells=D.dealt(3 - u, 100 + i))
                z.append(float(m @ b[:k] / np.sqrt(m @ V @ m)))
        out["deals"][kind] = z
        out[f"ridge {kind}"] = getattr(v, "chosen", None)
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1)
    print(f"{args.set}: {out['decks']} decks, {out['read']} of {sampled} drafts read")


def diff(xs):
    x = np.array(xs)
    return [float(x.mean()), float(x.std(ddof=1) / np.sqrt(len(x)))]


if __name__ == "__main__":
    main()
