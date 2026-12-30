"""One set of headroom B (PROTOCOL.md): do card names, then pairs of cards, say
more about a deck's results than judge C's facts?

    python pairs_fit.py --features SET.npz --decks decks.json.gz --judge C.json \
        [--wire drafts.json.gz] --out SET.json

--features is meas_features.py's output for the same decks: every deck's facts
are on the rating half its draft is NOT in. Decks of one half are fit and tested
by themselves (5 folds by draft), so no result here is in any rating used, for
training or test decks. Then the halves swap.
"""

import argparse
import gzip
import json
import multiprocessing
import os
import sys
import time
from collections import Counter

import numpy as np
from scipy import sparse
from scipy.optimize import minimize

HERE = os.path.dirname(os.path.abspath(__file__))
for d in ("2026-12-17-measurement", "2026-11-22-deck-value/judge2"):
    sys.path.insert(0, os.path.join(HERE, "..", d))
sys.path.insert(0, os.path.join(HERE, "..", "..", "Tools", "DeckScoreFit"))
from decks import deck_hash  # noqa: E402
from frozen import Judge  # noqa: E402
from judge2 import TERMS, terms  # noqa: E402

FOLDS = 5
FOLD_SALT, INNER_SALT, HALF_SALT = "pairs-fold", "pairs-inner", "pairs-half"
CARD_MIN, PAIR_MIN = 200, 200          # decks a card or a pair must be in
FACT_RIDGE = 10.0                      # as judge C's
CARD_GRID = (30.0, 100.0, 300.0, 1000.0, 3000.0, 10000.0, 30000.0)
PAIR_GRID = (1000.0, 3000.0, 10000.0, 30000.0, 100000.0, 1000000.0)
PLANT_GAIN = 3e-4                      # log loss a game a planted synergy is worth: the protocol's bar
BASICS = {"Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes"}


def expit(x):
    return 1.0 / (1.0 + np.exp(-x))


def loss(eta, wins, games):
    """Negative log likelihood of each cell."""
    return np.logaddexp(0.0, eta) * games - wins * eta


def fit(X, wins, games, pen, offset=0.0):
    """Ridge logistic fit: minimizes the loss + sum(pen * beta^2)."""
    w = games * 0.25
    scale = 1.0 / np.sqrt(np.asarray(X.multiply(X).T @ w).ravel() + 2 * pen + 1e-6)

    def f(u):
        b = u * scale
        eta = X @ b + offset
        g = X.T @ (games * expit(eta) - wins) + 2 * pen * b
        return loss(eta, wins, games).sum() + (pen * b * b).sum(), g * scale

    r = minimize(f, np.zeros(X.shape[1]), jac=True, method="L-BFGS-B",
                 options={"maxiter": 400, "ftol": 1e-10, "gtol": 1e-3, "maxcor": 20})
    return r.x * scale


def dummies(values, least=1):
    """Indicators of each value but the most common, as a sparse matrix."""
    names = [v for v, n in Counter(values).most_common()[1:] if n >= least]
    col = {v: j for j, v in enumerate(names)}
    rows = [(i, col[v]) for i, v in enumerate(values) if v in col]
    r, c = (np.array(x) for x in zip(*rows)) if rows else (np.zeros(0, int), np.zeros(0, int))
    return sparse.csr_matrix((np.ones(len(r)), (r, c)), shape=(len(values), len(names)))


def card_matrix(decks):
    """Copies of each card in at least CARD_MIN decks; basics left out."""
    seen = Counter(n for d in decks for n in d if n not in BASICS)
    names = sorted(n for n, k in seen.items() if k >= CARD_MIN)
    col = {n: j for j, n in enumerate(names)}
    r, c, v = [], [], []
    for i, d in enumerate(decks):
        for n, k in d.items():
            if n in col:
                r.append(i), c.append(col[n]), v.append(float(k))
    return sparse.csr_matrix((v, (r, c)), shape=(len(decks), len(names))), names


def pair_matrix(cards):
    """1 where a deck has both cards, for pairs in at least PAIR_MIN decks."""
    B = (cards > 0).astype(np.float64).tocsr()
    n = B.shape[1]
    both = np.asarray((B.T @ B).todense())
    a, b = np.where(np.triu(both, 1) >= PAIR_MIN)
    index = -np.ones((n, n), dtype=np.int64)
    index[a, b] = np.arange(len(a))
    rows, cols = [], []
    for i in range(B.shape[0]):
        x = np.sort(B.indices[B.indptr[i]:B.indptr[i + 1]])
        j = index[x[:, None], x[None, :]]
        j = j[np.triu_indices(len(x), 1)]
        j = j[j >= 0]
        rows.append(np.full(len(j), i)), cols.append(j)
    r, c = np.concatenate(rows), np.concatenate(cols)
    return sparse.csr_matrix((np.ones(len(r)), (r, c)), shape=(B.shape[0], len(a)))


class Data:
    """The decks of one rating half, as cells (deck, on the play)."""

    def __init__(self, z, keep, decks, colors, judge):
        comp = z["comp"][keep]
        names = [str(x) for x in z["comp_names"]]
        T = np.array([[terms(dict(zip(names, row)))[k] for k in TERMS] for row in comp], dtype=float)
        facts = np.column_stack([z["score"][keep], T, z["spell"][keep]])
        if judge.columns != ["score", *TERMS, *[str(x) for x in z["spell_names"]]]:
            raise SystemExit("the judge's columns aren't the features file's")
        self.c_part = ((facts - judge.mu) / judge.sd) @ judge.beta
        facts = np.column_stack([facts, z["land"][keep]])
        sd = facts.std(axis=0)
        self.facts = (facts - facts.mean(axis=0)) / np.where(sd > 0, sd, 1.0)
        self.draft = np.array([i.rsplit(":", 1)[0] for i in z["id"][keep]])
        self.player = sparse.hstack([dummies(z[k][keep].tolist(), 50) for k in ("skill", "experience", "rank")])
        self.colors = dummies(colors, 200)
        self.cards, self.names = card_matrix(decks)
        self.pairs = pair_matrix(self.cards)
        cells = z["cells"][keep].astype(float)
        n = len(self.draft)
        deck, play = np.repeat(np.arange(n), 2), np.tile([1.0, 0.0], n)
        wins, games = cells[:, [0, 2]].ravel(), cells[:, [1, 3]].ravel()
        ok = games > 0
        self.deck, self.play, self.wins, self.games = deck[ok], play[ok], wins[ok], games[ok]
        self.fold = np.array([deck_hash(d, FOLD_SALT) % FOLDS for d in self.draft])[self.deck]
        self.inner = np.array([deck_hash(d, INNER_SALT) % 5 == 0 for d in self.draft])[self.deck]
        self.small = np.array([deck_hash(d, HALF_SALT) % 2 == 0 for d in self.draft])[self.deck]

        def cell(M):
            return sparse.csr_matrix(M)[self.deck]

        ctrl = sparse.hstack([np.ones((len(self.deck), 1)), self.play[:, None], cell(self.player)])
        base = [(ctrl, 1e-3)]
        frozen, facts_c = (cell(self.c_part[:, None]), 1e-3), (cell(self.facts), FACT_RIDGE)
        self.blocks = {
            "controls": base,
            "C": base + [frozen],
            "facts": base + [facts_c],
            "colors": base + [facts_c, (cell(self.colors), 10.0)],
        }
        self.cards_c, self.pairs_c = cell(self.cards), cell(self.pairs)

    def design(self, model, card_pen=None, pair_pen=None):
        """(matrix, penalties) of a model on every cell."""
        blocks = list(self.blocks["colors" if model in ("cards", "pairs") else model])
        if model in ("cards", "pairs"):
            blocks.append((self.cards_c, card_pen))
        if model == "pairs":
            blocks.append((self.pairs_c, pair_pen))
        return (sparse.hstack([b for b, _ in blocks]).tocsr(),
                np.concatenate([np.full(b.shape[1], p) for b, p in blocks]))


def tune(D, train, wins, model, grid, card_pen=None):
    """The grid's penalty with the least loss on the training folds' inner fifth."""
    a, b = train & ~D.inner, train & D.inner
    X, p = D.design(model, *((-1.0,) if model == "cards" else (card_pen, -1.0)))  # -1 marks the tuned columns
    Xa, Xb, tuned = X[a], X[b], p == -1.0
    del X
    best = None
    for pen in grid:
        beta = fit(Xa, wins[a], D.games[a], np.where(tuned, pen, p))
        value = loss(Xb @ beta, wins[b], D.games[b]).sum()
        if best is None or value < best[0]:
            best = (value, pen)
    return best[1]


def boost(D, train, offset):
    """LightGBM on the facts and card counts, from C and the controls: every
    cell's log odds."""
    import lightgbm

    X = sparse.hstack([sparse.csr_matrix(D.facts), D.cards]).tocsr()[D.deck].astype(np.float32)

    def rows(m):
        i = np.where(m)[0]
        return lightgbm.Dataset(sparse.vstack([X[i], X[i]]), label=np.r_[np.ones(len(i)), np.zeros(len(i))],
                                weight=np.r_[D.wins[i], D.games[i] - D.wins[i]],
                                init_score=np.r_[offset[i], offset[i]], free_raw_data=False)

    params = {"objective": "binary", "learning_rate": 0.05, "num_leaves": 15, "min_data_in_leaf": 200,
              "verbose": -1, "num_threads": 1, "seed": 1, "deterministic": True}
    model = lightgbm.train(params, rows(train & ~D.inner), num_boost_round=2000, valid_sets=[rows(train & D.inner)],
                           callbacks=[lightgbm.early_stopping(50, verbose=False)])
    return offset + model.predict(X, raw_score=True, num_iteration=model.best_iteration), model.best_iteration


def planted(D, eta, kind, rng):
    """(wins, true extra log odds): results redrawn with pair effects worth about
    PLANT_GAIN a game, over what the card names already say."""
    k = D.pairs.shape[1]
    effect = rng.normal(size=k)
    if kind == "sparse":
        effect *= rng.random(k) < 0.02
    extra = np.asarray(D.pairs_c @ effect).ravel()
    # What single cards can say of it isn't synergy.
    X = sparse.hstack([np.ones((len(eta), 1)), D.cards_c]).tocsr()
    A = np.asarray((X.T @ X.multiply(D.games[:, None]).tocsr()).todense()) + 1e-3 * np.eye(X.shape[1])
    extra -= X @ np.linalg.solve(A, X.T @ (D.games * extra))
    extra *= np.sqrt(8 * PLANT_GAIN / np.average(extra ** 2, weights=D.games))
    return rng.binomial(D.games.astype(int), expit(eta + extra)).astype(float), extra


def by_draft(D, mask, x):
    """Sums of x over the masked cells of each draft."""
    _, i = np.unique(D.draft[D.deck[mask]], return_inverse=True)
    return np.bincount(i, weights=x[mask])


def paired(D, mask, better, worse, wins):
    """Loss a game that better saves over worse: [sum, sum of squares by draft,
    games, drafts]."""
    d = by_draft(D, mask, loss(worse, wins, D.games) - loss(better, wins, D.games))
    return [float(d.sum()), float((d ** 2).sum()), float(D.games[mask].sum()), len(d)]


MODELS = ("controls", "C", "facts", "colors", "cards", "pairs", "cards-half", "pairs-half", "boost")
PAIRS = (("C", "controls"), ("facts", "C"), ("colors", "facts"), ("cards", "colors"), ("pairs", "cards"),
         ("pairs", "C"), ("cards", "C"), ("boost", "cards"), ("boost", "C"), ("pairs-half", "cards-half"),
         ("cards-half", "colors"))


def fit_cards_pairs(D, train, wins):
    """({"cards": log odds, "pairs": log odds}, their penalties), fit on train."""
    card = tune(D, train, wins, "cards", CARD_GRID)
    pair = tune(D, train, wins, "pairs", PAIR_GRID, card)
    eta = {}
    for m, pens in (("cards", (card,)), ("pairs", (card, pair))):
        X, p = D.design(m, *pens)
        eta[m] = X @ fit(X[train], wins[train], D.games[train], p)
    return eta, {"cards": card, "pairs": pair}


def run_fold(D, k):
    """The test fold's log odds by every model."""
    train, test = D.fold != k, D.fold == k
    eta = {}
    for m in ("controls", "C", "facts", "colors"):
        X, p = D.design(m)
        eta[m] = X @ fit(X[train], D.wins[train], D.games[train], p)
    both, pens = fit_cards_pairs(D, train, D.wins)
    eta.update(both)
    # Half the training drafts, same penalties: is the gain still growing with data?
    use = train & D.small
    for m, q in (("cards", (pens["cards"],)), ("pairs", (pens["cards"], pens["pairs"]))):
        X, p = D.design(m, *q)
        eta[m + "-half"] = X @ fit(X[use], D.wins[use], D.games[use], p)
    eta["boost"], pens["rounds"] = boost(D, train, eta["C"])
    return {m: e[test] for m, e in eta.items()}, pens


def run_planted(D, kind, seed):
    """What the same steps recover of a synergy known to be there: results are
    redrawn from the card model's log odds plus the planted effects, and fold 0
    is the test fold."""
    rng, train, test = np.random.default_rng(seed), D.fold != 0, D.fold == 0
    X, p = D.design("cards", 300.0)
    truth = X @ fit(X, D.wins, D.games, p)
    if kind == "none":
        wins, extra = rng.binomial(D.games.astype(int), expit(truth)).astype(float), np.zeros(len(truth))
    else:
        wins, extra = planted(D, truth, kind, rng)
    eta, pens = fit_cards_pairs(D, train, wins)
    return {"recovered": paired(D, test, eta["pairs"], eta["cards"], wins),
            "there": paired(D, test, truth + extra, truth, wins), "chosen": pens}


KINDS = ("dense", "sparse", "none")
DATA = None  # the half being worked on, shared with forked workers


def work(task):
    t0, (what, arg) = time.time(), task
    got = run_fold(DATA, arg) if what == "fold" else run_planted(DATA, arg, KINDS.index(arg) + 1)
    print(f"{what} {arg}: {time.time() - t0:.0f}s", flush=True)
    return got


def run_half(D, jobs, what=("fold", "planted")):
    global DATA
    DATA = D
    tasks = [("fold", k) for k in range(FOLDS)] * ("fold" in what) + [("planted", k) for k in KINDS] * ("planted" in what)
    if jobs > 1:
        with multiprocessing.get_context("fork").Pool(jobs) as pool:
            got = dict(zip(tasks, pool.map(work, tasks, chunksize=1)))
    else:
        got = {t: work(t) for t in tasks}
    out = {"decks": len(D.draft), "cards": D.cards.shape[1], "pairs": D.pairs.shape[1]}
    if "fold" in what:
        eta = {m: np.zeros(len(D.deck)) for m in MODELS}
        for k in range(FOLDS):
            for m in MODELS:
                eta[m][D.fold == k] = got["fold", k][0][m]
        everything = np.ones(len(D.deck), dtype=bool)
        out["chosen"] = [got["fold", k][1] for k in range(FOLDS)]
        out["gains"] = {f"{a} - {b}": paired(D, everything, eta[a], eta[b], D.wins) for a, b in PAIRS}
    if "planted" in what:
        out["planted"] = {k: got["planted", k] for k in KINDS}
    return out


def load(args):
    z = np.load(args.features)
    with gzip.open(args.decks, "rt", encoding="utf-8") as f:
        by_id = {d["id"]: d for d in json.load(f)}
    held = set()
    if args.wire:
        with gzip.open(args.wire, "rt", encoding="utf-8") as f:
            held = {d["id"] for d in json.load(f)}
    judge = Judge(args.judge)
    ids = [str(i) for i in z["id"]]
    ok = np.array([i.rsplit(":", 1)[0] not in held for i in ids])
    for h in (1, 2):
        keep = np.where(ok & (z["half"] == h))[0]
        mine = [by_id[ids[i]] for i in keep]
        yield h, Data(z, keep, [d["cards"] for d in mine], [d["main_colors"] for d in mine], judge)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for name in ("--features", "--decks", "--judge", "--out"):
        ap.add_argument(name, required=True)
    ap.add_argument("--wire", help="The advisor simulation drafts, left out")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--smoke", action="store_true", help="Planted checks of half 1 only: shows no real reading")
    args = ap.parse_args(argv)
    out = {"set": str(np.load(args.features)["set"]), "halves": {}}
    for h, D in load(args):
        print(f"half {h}: {len(D.draft)} decks, {D.cards.shape[1]} cards, {D.pairs.shape[1]} pairs", flush=True)
        out["halves"][h] = run_half(D, args.jobs, ("planted",) if args.smoke else ("fold", "planted"))
        if args.smoke:
            break
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1)


if __name__ == "__main__":
    main()
