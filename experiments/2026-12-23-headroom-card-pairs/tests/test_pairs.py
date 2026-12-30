import json
import os
import sys

import numpy as np
import pytest
from scipy import sparse

EXP = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
sys.path[:0] = [EXP, os.path.join(EXP, "..", "2026-12-17-measurement")]
import pairs_fit as P  # noqa: E402
import pairs_report as R  # noqa: E402
from meas_data import newton  # noqa: E402


def test_fit_matches_newton():
    rng = np.random.default_rng(0)
    X = np.column_stack([np.ones(3000), rng.normal(size=(3000, 4)), 5 * rng.normal(size=3000)])
    games = rng.integers(1, 6, 3000).astype(float)
    wins = rng.binomial(games.astype(int), P.expit(X @ [0.2, 0.3, -0.1, 0, 0.05, 0.01])).astype(float)
    pen = np.array([0.0, 10, 10, 10, 200, 10])
    want, _ = newton(X, wins, games, ridge=pen)
    assert P.fit(sparse.csr_matrix(X), wins, games, pen) == pytest.approx(want, abs=2e-4)


def test_cards_and_pairs(monkeypatch):
    monkeypatch.setattr(P, "CARD_MIN", 2)
    monkeypatch.setattr(P, "PAIR_MIN", 2)
    decks = [{"A": 2, "B": 1, "Forest": 8}, {"A": 1, "B": 1, "C": 1}, {"C": 3, "A": 1}, {"D": 1, "C": 1}]
    cards, names = P.card_matrix(decks)
    assert names == ["A", "B", "C"]
    assert cards.toarray().tolist() == [[2, 1, 0], [1, 1, 1], [1, 0, 3], [0, 0, 1]]
    # A+B and A+C are each in two decks, B+C in one.
    assert P.pair_matrix(cards).toarray().tolist() == [[1, 0], [1, 1], [0, 1], [0, 0]]


class Fake(P.Data):
    """Random decks of 12 of 30 cards."""

    def __init__(self, n=6000, seed=0):
        rng = np.random.default_rng(seed)
        self.draft = np.array([f"d{i // 2}" for i in range(n)])
        has = np.argsort(rng.random((n, 30)), axis=1) < 12
        self.cards = sparse.csr_matrix(has.astype(float))
        self.facts = rng.normal(size=(n, 3))
        self.pairs = P.pair_matrix(self.cards)
        self.deck, self.play = np.repeat(np.arange(n), 2), np.tile([1.0, 0.0], n)
        self.games = np.full(2 * n, 3.0)
        self.wins = rng.binomial(3, P.expit(0.3 * self.facts[self.deck, 0])).astype(float)
        h = lambda salt, m: np.array([P.deck_hash(d, salt) % m for d in self.draft])[self.deck]  # noqa: E731
        self.fold, self.inner, self.small = h("f", 5), h("i", 5) == 0, h("s", 2) == 0
        one = (sparse.csr_matrix(np.ones((2 * n, 1))), 1e-3)
        f = (sparse.csr_matrix(self.facts[self.deck]), 10.0)
        self.blocks = {"controls": [one], "C": [one, f], "facts": [one, f], "colors": [one, f]}
        self.cards_c, self.pairs_c = self.cards[self.deck], self.pairs[self.deck]


def test_planted_size_and_what_cards_cannot_say():
    D = Fake()
    _, extra = P.planted(D, np.zeros(len(D.deck)), "dense", np.random.default_rng(1))
    assert np.average(extra ** 2, weights=D.games) == pytest.approx(8 * P.PLANT_GAIN)
    assert np.abs(D.cards_c.T @ (D.games * extra)).max() < 1e-3 * len(extra)


def test_strong_synergy_is_found_and_none_is_not(monkeypatch):
    monkeypatch.setattr(P, "PLANT_GAIN", 0.02)
    share = []
    for n in (6000, 24000):
        D = Fake(n)
        got = P.run_planted(D, "sparse", 1)
        assert got["recovered"][0] > 3 * got["recovered"][1] ** 0.5
        share.append(got["recovered"][0] / got["there"][0])
    print(share)
    assert share[1] > 0.6 and share[1] > share[0]  # more decks recover more of it
    none = P.run_planted(D, "none", 1)["recovered"]
    assert none[0] < 2 * none[1] ** 0.5


def test_run_half_keeps_test_folds_out(monkeypatch):
    D = Fake(1500)
    monkeypatch.setattr(P, "boost", lambda D, train, offset: (offset, 1))
    seen = []
    fit = P.fit
    monkeypatch.setattr(P, "fit", lambda X, w, g, p, **k: seen.append(X.shape[0]) or fit(X, w, g, p, **k))
    out = P.run_half(D, 1, ("fold",))
    assert max(seen) < len(D.deck)  # nothing is fit on every deck
    assert set(out["gains"]) == {f"{a} - {b}" for a, b in P.PAIRS} == {n for n, _ in R.ROWS}
    assert out["gains"]["C - controls"][0] > 0 and out["gains"]["C - controls"][3] == 750


def result(pairs, dense=1.0, cards=0.0, none=0.0, boost=-1.0):
    def cell(x):
        return [x * 1e-4 * 1e6, 1.0 + (x * 100) ** 2 / 1e5, 1e6, 1e5]

    gains = {n: cell(0) for n, _ in R.ROWS} | {"C - controls": cell(30), "pairs - cards": cell(pairs),
                                               "boost - cards": cell(boost), "cards - C": cell(cards)}
    plant = {k: {"recovered": cell(v), "there": cell(3)} for k, v in (("dense", dense), ("sparse", 2.0), ("none", none))}
    return {"gains": gains, "planted": plant, "decks": 5, "cards": 6, "pairs": 7}


@pytest.mark.parametrize("kw,want", [
    ({"pairs": 3.5}, "WORTH MODELING"),
    ({"pairs": 0.1, "boost": 3.2}, "WORTH MODELING"),
    ({"pairs": 0.5}, "LITTLE SYNERGY"),
    ({"pairs": 1.5}, "NOT USABLE FROM THIS DATA"),
    ({"pairs": 0.0, "dense": 0.0}, "NOT USABLE FROM THIS DATA"),
])
def test_synergy_verdict(tmp_path, kw, want):
    (tmp_path / "X.json").write_text(json.dumps({"set": "X", "halves": {h: result(**kw) for h in "12"}}))
    lines, out = R.report(*R.load(str(tmp_path), ["X"]))
    assert out["synergy"] == want and any(want in x for x in lines)


def test_failed_check_shows_no_reading(tmp_path):
    (tmp_path / "X.json").write_text(json.dumps({"set": "X", "halves": {h: result(0.5, none=1.0) for h in "12"}}))
    assert R.report(*R.load(str(tmp_path), ["X"]))[1] == {"r0": False}
    lines, out = R.report(*R.load(str(tmp_path), ["X", "Y"]))
    assert out == {"r0": False} and not any("Gain" in x for x in lines)
