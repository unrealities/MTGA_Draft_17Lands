"""Facts and results of every drafter's deck in a set, and logistic fits on them.

    python games_fit.py --src APP --set LTR --games games.csv.gz --drafts drafts.json.gz \
        --ratings a.json.gz b.json.gz --out prep/LTR

Writes OUT/decks.npz and OUT/fits.json, the "set-facts" arm's two fits. A deck's
facts use the ratings of the half its draft is NOT in, so none of its games are in
them. The simulated drafts' own decks are left out.
"""

import argparse
import csv
import gzip
import json
import os
import sys
from collections import Counter

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
for tool in ("AdvisorReplay", "DeckScoreFit", "Experiments"):
    sys.path.insert(0, os.path.join(HERE, "..", "..", "Tools", tool))
from ratings import DumpNames, half  # noqa: E402

BASICS = {"Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes"}
PLAYER = ("user_game_win_rate_bucket", "user_n_games_bucket", "rank")
FULL_POOL = 45      # features.POOL_SIZE: a finished deck is never short
FACT_RIDGE = 10.0   # judge C's own, on standardized facts
KIT_JUDGES = os.path.join(HERE, "..", "..", "Tools", "Experiments", "judges")
with open(os.path.join(KIT_JUDGES, "C.json"), encoding="utf-8") as _f:
    C_COLUMNS = json.load(_f)["columns"]


def read_decks(lines, left_out=(), limit=0):
    """{draft:build: [cards, player, [wins, games on the play, wins, games on the draw]]}, 40-card decks."""
    lines = iter(lines)
    header = next(csv.reader([next(lines)]))
    col = {n: i for i, n in enumerate(header)}
    cards = [(i, n[5:]) for i, n in enumerate(header) if n.startswith("deck_")]
    decks, bad, left_out = {}, set(), set(left_out)
    for line in lines:
        row = next(csv.reader([line])) if '"' in line else line.rstrip("\r\n").split(",")
        draft = row[col["draft_id"]]
        key = f"{draft}:{row[col['build_index']]}"
        if draft in left_out or key in bad:
            continue
        d = decks.get(key)
        if d is None:
            if limit and len(decks) >= limit:
                continue
            deck = {n: int(float(row[i])) for i, n in cards if row[i] not in ("", "0", "0.0")}
            if sum(deck.values()) != 40:
                bad.add(key)
                continue
            d = decks[key] = [deck, [row[col[p]] for p in PLAYER], [0, 0, 0, 0]]
        at = 0 if row[col["on_play"]] == "True" else 2
        d[2][at] += row[col["won"]] == "True"
        d[2][at + 1] += 1
    return decks


def colors_of(app, cards):
    """The two colors most of the deck's spells need, as judges.py finds them."""
    from judges import spell_colors, split

    return "".join(sorted(spell_colors(app, split(app.deck(cards))[0])[:2]))


def expit(x):
    return 1 / (1 + np.exp(-x))


def newton(X, wins, games, ridge):
    """Ridge logistic fit: (slopes, inverse Hessian)."""
    b = np.zeros(X.shape[1])
    for _ in range(50):
        p = expit(X @ b)
        H = X.T @ (X * (games * p * (1 - p))[:, None]) + np.diag(2 * ridge + 1e-8)
        step = np.linalg.solve(H, X.T @ (wins - games * p) - 2 * ridge * b)
        b += step
        if np.abs(step).max() < 1e-7:
            return b, np.linalg.inv(H)
    raise SystemExit("the fit did not converge")


def dummies(values, least=50):
    """A column for each value but the most common, if it has enough decks."""
    names = [v for v, n in Counter(values).most_common()[1:] if n >= least]
    return np.array([[v == n for n in names] for v in values], dtype=float).reshape(len(values), len(names))


class Decks:
    """decks.npz, or some of it."""

    def __init__(self, path):
        z = np.load(path)
        self.half, self.names = z["half"], [str(x) for x in z["names"]]
        self.facts, self.cells = z["facts"], z["cells"].astype(float)
        self.colors, self.card_names = z["colors"], [str(x) for x in z["card_names"]]
        n = len(self.half)
        self.cards = np.zeros((n, len(self.card_names)), dtype=np.float32)
        self.cards[z["card_row"], z["card_col"]] = z["card_n"]
        self.player = np.column_stack([dummies(z["player"][:, j].tolist()) for j in range(3)])
        _, self.draft = np.unique(z["draft"], return_inverse=True)
        self.means = z["means"]

    def fit(self, h, X, ridge, cells=None, players=True, only=None):
        """Slopes on X from half h's results, their draft-clustered covariance, and
        the win rate. X and ridge are for the columns of interest."""
        at = self.half == h if only is None else (self.half == h) & only
        cells = (self.cells if cells is None else cells)[at]
        n, k = at.sum(), X.shape[1]
        rest = np.column_stack([np.ones(n)] + ([self.player[at]] if players else []))
        M = np.column_stack([X[at], rest])
        M = np.column_stack([np.vstack([M, M]), np.r_[np.ones(n), np.zeros(n)]])
        w, g, who = cells[:, [0, 2]].T.ravel(), cells[:, [1, 3]].T.ravel(), np.tile(self.draft[at], 2)
        ok = g > 0
        M, w, g, who = M[ok], w[ok], g[ok], who[ok]
        b, inv = newton(M, w, g, np.r_[ridge, np.full(M.shape[1] - k, 1e-3)])
        r = (w - g * expit(M @ b))[:, None] * M
        _, who = np.unique(who, return_inverse=True)
        S = np.column_stack([np.bincount(who, r[:, j]) for j in range(r.shape[1])])
        V = inv @ (S.T @ S) @ inv
        return b, V[:k, :k], w.sum() / g.sum()

    def full_slopes(self, h, X, ridge, only=None):
        """Every slope of fit(): X's, the intercept, the player's and the play's."""
        return self.fit(h, X, ridge, only=only)[0]

    def loss(self, h, X, b, only=None):
        """(log loss of each game, by draft, and games) of half h's decks under slopes b."""
        at = self.half == h if only is None else (self.half == h) & only
        c = self.cells[at]
        M = np.column_stack([X[at], np.ones(at.sum()), self.player[at]])
        out = np.zeros(at.sum())
        for play, j in ((1.0, 0), (0.0, 2)):
            eta = M @ b[:-1] + play * b[-1]
            out += np.logaddexp(0, eta) * c[:, j + 1] - c[:, j] * eta
        _, who = np.unique(self.draft[at], return_inverse=True)
        return np.bincount(who, out), c[:, [1, 3]].sum()

    def dealt(self, h, seed):
        """The results with half h's dealt at random between its decks."""
        cells, at = self.cells.copy(), np.where(self.half == h)[0]
        cells[at] = cells[np.random.default_rng(seed).permutation(at)]
        return cells


def scaled(X):
    mu, sd = X.mean(axis=0), X.std(axis=0)
    sd[sd < 1e-9] = 1.0
    return mu, sd


def head_fits(D):
    """The set-facts arm: judge C's facts, fit on each half's results alone."""
    X = D.facts[:, [D.names.index(c) for c in C_COLUMNS]]
    out = {}
    for h in (1, 2):
        mu, sd = scaled(X[D.half == h])
        b, _, _ = D.fit(h, (X - mu) / sd, np.full(X.shape[1], FACT_RIDGE))
        out[str(h)] = {"columns": C_COLUMNS, "mu": mu.tolist(), "sd": sd.tolist(),
                       "beta": b[: len(C_COLUMNS)].tolist(), "mean": float(D.means[h - 1])}
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    for k in ("--src", "--set", "--games", "--drafts", "--out"):
        ap.add_argument(k, required=True)
    ap.add_argument("--ratings", nargs=2, required=True)
    ap.add_argument("--limit", type=int, default=0, help="Only the first N decks (a smoke run)")
    args = ap.parse_args(argv)
    sys.path.insert(0, os.path.abspath(args.src))
    import features
    from judges import deck_facts

    with gzip.open(args.drafts, "rt", encoding="utf-8") as f:
        sampled = [d["id"] for d in json.load(f)]
    with gzip.open(args.games, "rt", encoding="utf-8", newline="") as f:
        decks = read_decks(f, sampled, args.limit)
    apps = {h: features.App(p) for h, p in zip((1, 2), args.ratings)}
    for a in apps.values():
        a.full_names = DumpNames(a.full_names)
    keep, facts, colors, skipped = [], [], [], 0
    for key, (cards, _, _) in decks.items():
        app = apps[3 - half(key)]
        got = deck_facts(app, cards, FULL_POOL)
        if got is None:
            skipped += 1
            continue
        keep.append(key), facts.append(got), colors.append(colors_of(app, cards))
    if skipped > 0.02 * len(decks):
        raise SystemExit(f"{skipped} of {len(decks)} decks have a card without data")
    names, card_names = list(facts[0]), sorted({n for k in keep for n in decks[k][0]} - BASICS)
    at = {n: j for j, n in enumerate(card_names)}
    rows = [(i, at[n], c) for i, k in enumerate(keep) for n, c in decks[k][0].items() if n in at]
    r, c, v = (np.array(x) for x in zip(*rows))
    os.makedirs(args.out, exist_ok=True)
    path = os.path.join(args.out, "decks.npz")
    np.savez_compressed(
        path, names=np.array(names), facts=np.array([[f[n] for n in names] for f in facts], dtype=float),
        half=np.array([half(k) for k in keep]), draft=np.array([k.split(":")[0] for k in keep]),
        player=np.array([decks[k][1] for k in keep]), cells=np.array([decks[k][2] for k in keep]),
        colors=np.array(colors), card_names=np.array(card_names), card_row=r, card_col=c, card_n=v,
        means=np.array([apps[h].metrics.get_metrics("All Decks", "gihwr")[0] for h in (1, 2)]))
    D = Decks(path)
    with open(os.path.join(args.out, "fits.json"), "w", encoding="utf-8") as f:
        json.dump({"set": args.set, "fits": head_fits(D)}, f)
    print(f"{args.set}: {len(keep)} decks, {int(D.cells[:, [1, 3]].sum())} games, {skipped} skipped, "
          f"unmatched {dict(apps[1].unmatched.most_common(5))}")


if __name__ == "__main__":
    main()
