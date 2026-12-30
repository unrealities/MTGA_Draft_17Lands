"""What one set's game results say headroom A's decks are worth (PROTOCOL.md).

    python results_fit.py --set HOB --facts facts/HOB.npz --results results/HOB.npz \
        --changes changes/HOB.npz --judges C.json D.json --out fit/HOB.json [--deals 20] [--smoke]

Two readings of a head's decks less the base's, in points of game win rate:

- facts: results are fit on every deck fact the judges read;
- judges: results are fit on three numbers a deck, the deck score and the parts
  of judges C and D, so the results choose how much of each to believe.

--smoke deals the results at random before anything is read.
"""

import argparse
import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
for p in ("2026-12-17-measurement", "2026-11-22-deck-value/judge2", "2026-12-20-judge-disagreement"):
    sys.path.insert(0, os.path.join(HERE, "..", p))
from changes import HEADS  # noqa: E402
from frozen import Judge  # noqa: E402
from meas_data import expit, newton  # noqa: E402
from size import dummies  # noqa: E402

BUCKETS = ("skill", "experience", "rank")


class Decks:
    """Fresh decks: controls, results and (play, draw) cells."""

    def __init__(self, d, wins):
        n = len(d["id"])
        self.controls = np.column_stack([np.ones(n)] + [c for k in BUCKETS for c in dummies(d[k])])
        self.games, self.wins = d["games"].astype(float), wins.astype(float)
        if (self.wins > self.games).any():
            raise SystemExit("more wins than games")
        _, self.who = np.unique([i.rsplit(":", 1)[0] for i in d["id"].tolist()], return_inverse=True)

    def dealt(self, seed):
        """The same decks with whole decks' results dealt to other decks."""
        at = np.random.default_rng(seed).permutation(len(self.games))
        out = object.__new__(Decks)
        out.controls, out.who = self.controls, self.who
        out.games, out.wins = self.games[at], self.wins[at]
        return out


def fit(D, X, players=True):
    """(slopes on X, their draft-clustered covariance, win rate)."""
    n, k = X.shape
    M = np.column_stack([X, D.controls if players else D.controls[:, :1]])
    M = np.column_stack([np.vstack([M, M]), np.r_[np.ones(n), np.zeros(n)]])
    w, g = D.wins.T.ravel(), D.games.T.ravel()
    ok = g > 0
    M, w, g, who = M[ok], w[ok], g[ok], np.r_[D.who, D.who][ok]
    b, inv = newton(M, w, g, ridge=np.full(M.shape[1], 1e-3))
    r = (w - g * expit(M @ b))[:, None] * M
    S = np.column_stack([np.bincount(who, r[:, j], who.max() + 1) for j in range(r.shape[1])])
    V = inv @ (S.T @ S) @ inv
    return b[:k], V[:k, :k], w.sum() / g.sum()


def read(fitted, sd, change):
    """[points, SE]: the slopes times the mean change. The SE counts both the
    slopes' error and the spread of the change over drafts."""
    b, V, p = fitted
    Z = change / sd
    m, each = Z.mean(axis=0), Z @ b
    unit = 100 * p * (1 - p)
    return [float(unit * m @ b), float(unit * np.sqrt(m @ V @ m + each.var(ddof=1) / len(each)))]


def views(names, judges):
    """{view: facts -> regressors}."""
    at = {n: i for i, n in enumerate(names)}

    def part(j, X):
        M = X[:, [at[c] for c in j.columns]]
        return ((M - j.mu) / j.sd) @ j.beta if j.booster is None else j.booster.predict(M, raw_score=True)

    return {"facts": lambda X: X,
            "judges": lambda X: np.column_stack([X[:, at["score"]]] + [part(j, X) for j in judges])}


def no_decks(code, c, of, smoke):
    """A set whose every draft trained the judges: only what the judges say of
    the change, in points at an even win rate. There is nothing to fit."""
    m = {h: (of(c[f"{h} head"]) - of(c[f"{h} base"])).mean(axis=0) for h in HEADS}
    return {"set": code, "decks": 0, "games": 0, "smoke": smoke, "drafts": int(c["drafts"]),
            "says": {h: {"C": float(25 * m[h][1]), "D": float(25 * m[h][2])} for h in HEADS}}


def save(path, out):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1)
    print(f"{out['set']}: {out['decks']} fresh decks, {out['games']} games")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for k in ("--set", "--facts", "--results", "--changes", "--out"):
        ap.add_argument(k, required=True)
    ap.add_argument("--judges", nargs=2, required=True, help="C.json D.json")
    ap.add_argument("--deals", type=int, default=20)
    ap.add_argument("--smoke", action="store_true")
    args = ap.parse_args(argv)
    d, r, c = np.load(args.facts), np.load(args.results), np.load(args.changes)
    names = [str(x) for x in d["names"]]
    if not np.array_equal(d["id"], r["id"]) or names != [str(x) for x in c["names"]]:
        raise SystemExit("facts, results and changes don't line up")
    judges = [Judge(j) for j in args.judges]
    if not len(d["id"]):
        return save(args.out, no_decks(args.set, c, views(names, judges)["judges"], args.smoke))
    D = Decks(d, r["wins"])
    if args.smoke:
        D = D.dealt(0)
    out = {"set": args.set, "decks": len(d["id"]), "games": int(D.games.sum()), "smoke": args.smoke,
           "drafts": int(c["drafts"]), "says": {}, "readings": {}, "without players": {}, "slopes": {}, "deals": {}}
    unit = 100 * (p := D.wins.sum() / D.games.sum()) * (1 - p)
    for view, of in views(names, judges).items():
        X = of(d["facts"])
        sd = X.std(axis=0)
        sd[sd == 0] = 1.0
        change = {h: of(c[f"{h} head"]) - of(c[f"{h} base"]) for h in HEADS}
        if view == "judges":
            for h in HEADS:
                m = change[h].mean(axis=0)
                out["says"][h] = {"C": float(unit * m[1]), "D": float(unit * m[2])}
        Z = (X - X.mean(axis=0)) / sd
        full, bare = fit(D, Z), fit(D, Z, players=False)
        out["readings"][view] = {h: read(full, sd, change[h]) for h in HEADS}
        out["without players"][view] = {h: read(bare, sd, change[h]) for h in HEADS}
        if view == "judges":
            out["slopes"] = {k: [float(b / s), float(v ** 0.5 / s)] for k, b, v, s in
                             zip(("deck score", "C", "D"), full[0], np.diag(full[1]), sd)}
        # Readings with results dealt at random, without the spread of the change:
        # they should average zero and spread as their SE says.
        m = {h: change[h].mean(axis=0) / sd for h in HEADS[:1]}
        zs = []
        for i in range(args.deals):
            b, V, _ = fit(D.dealt(1000 + i), Z)
            zs.append(float(m[HEADS[0]] @ b / np.sqrt(m[HEADS[0]] @ V @ m[HEADS[0]])))
        out["deals"][view] = zs
    save(args.out, out)


if __name__ == "__main__":
    main()
