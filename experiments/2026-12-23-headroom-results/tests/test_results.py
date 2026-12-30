import json
import os
import sys

import numpy as np
import pytest

EXP = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
sys.path.insert(0, EXP)
import changes as C  # noqa: E402
import results_fit as F  # noqa: E402
import results_report as R  # noqa: E402


def fresh(n=20000, slope=0.2, lean=0.0, seed=0):
    """Decks with two facts; results follow the first, and skilled players have more of it."""
    rng = np.random.default_rng(seed)
    skill = rng.integers(0, 3, n)
    X = rng.normal(size=(n, 2)) + lean * skill[:, None]
    games = rng.integers(1, 5, (n, 2))
    p = F.expit(0.1 + slope * X[:, 0] + 0.2 * skill)
    wins = rng.binomial(games, p[:, None])
    d = {"id": np.array([f"d{i // 2}:{i % 2}" for i in range(n)]), "games": games,
         "skill": skill.astype(str), "experience": np.full(n, "x"), "rank": np.full(n, "y")}
    return F.Decks(d, wins), X


def test_reading_recovers_the_change():
    D, X = fresh()
    change = np.random.default_rng(1).normal([0.5, 3.0], 0.1, (200, 2))
    m, se = F.read(F.fit(D, X), np.ones(2), change)
    assert m == pytest.approx(25 * 0.2 * 0.5, abs=4 * se) and 0 < se < 0.6


def test_player_controls_take_out_a_lean():
    D, X = fresh(slope=0.0, lean=1.0)
    change = np.ones((50, 2)) + np.random.default_rng(1).normal(0, 0.01, (50, 2))
    with_, without = (F.read(F.fit(D, X, players=p), np.ones(2), change) for p in (True, False))
    assert abs(with_[0]) < 4 * with_[1] and without[0] > 5 * without[1]


def test_dealt_results_keep_games_with_wins_and_decks_in_place():
    D, _ = fresh(2000)
    E = D.dealt(3)
    assert (E.wins <= E.games).all() and E.wins.sum() == D.wins.sum()
    assert not np.array_equal(E.games, D.games) and E.controls is D.controls


@pytest.mark.parametrize("facts,judges,fb,jb,want", [
    ([0.6, 0.05], [0.4, 0.05], [0.7, 0.05], [0.5, 0.05], "SUPPORTED"),
    ([0.6, 0.05], [0.4, 0.05], [0.7, 0.05], [0.9, 0.05], "SUPPORTED, WEAKLY"),
    ([0.6, 0.05], [0.1, 0.05], [0.7, 0.05], [0.2, 0.05], "NOT SETTLED"),
    ([0.1, 0.05], [0.1, 0.05], [0.1, 0.05], [0.1, 0.05], "NOT WORTH IT"),
    ([0.35, 0.20], [0.4, 0.05], [0.35, 0.05], [0.4, 0.05], "NOT SETTLED"),
])
def test_verdict(facts, judges, fb, jb, want):
    assert R.verdict(facts, judges, fb, jb) == want


def one(s, decks=30000, c=0.707, bad=-1.5, z=(1.0, -1.0) * 10):
    r = {"c-value-2": [0.6, 0.1], "c-value": [0.5, 0.1], "gihwr-only": [bad, 0.1]}
    both = {"facts": r, "judges": r}
    return {"set": s, "decks": decks, "games": 5 * decks, "smoke": False, "drafts": 256,
            "says": {h: {"C": c, "D": 0.2} for h in r}, "readings": both, "without players": both,
            "slopes": {k: [0.5, 0.1] for k in ("deck score", "C", "D")}, "deals": {v: list(z) for v in both}}


def test_report_leaves_out_small_sets_and_checks():
    every = {"A": one("A"), "B": one("B"), "C": one("C", decks=100)}
    lines, out = R.report(every, ["A", "B", "C"])
    assert out["sets"] == ["A", "B"] and out["verdict"] == "SUPPORTED"
    assert any("left out" in x for x in lines)
    for broken in (one("A", c=0.4), one("A", bad=0.0), one("A", z=(3.0, -3.0) * 10), one("A", z=(1.5, 0.5) * 10)):
        assert R.report({"A": broken}, ["A"])[1] == {"r0": False}
    assert R.report(every, ["A", "B", "C", "D"])[1] == {"r0": False}


def test_a_set_with_no_fresh_decks_is_left_out_but_counted():
    c = {"drafts": np.array(2)}
    for h in F.HEADS:
        c[f"{h} head"], c[f"{h} base"] = np.full((2, 3), 0.03), np.zeros((2, 3))
    empty = F.no_decks("C", c, lambda X: X, False)
    assert empty["says"]["c-value-2"]["C"] == pytest.approx(0.75)
    lines, out = R.report({"A": one("A"), "C": empty}, ["A", "C"])
    assert out["sets"] == ["A"] and out["verdict"] == "SUPPORTED"
    assert any(x.startswith("| C | 0 ") for x in lines)


def test_drafts_never_simulated_are_not_missing_decks(tmp_path):
    drafts = [{"id": "a", "sim": None}, {"id": "b", "sim": {"cards": ["2 Plains"], "pool_size": 42, "full": {"entry": None}}},
              {"id": "c", "sim": {"cards": ["2 Plains"], "pool_size": 42, "full": {"entry": {"rating": 1}}}}]
    (tmp_path / "X-base-0.json").write_text(json.dumps({"drafts": drafts}))
    assert C.decks(str(tmp_path), "X", "base") == {"b": None, "c": ({"Plains": 2}, 42)}
