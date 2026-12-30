import json
import os
import sys

import numpy as np
import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import games_fit as G  # noqa: E402
import set_read as R  # noqa: E402
import set_report as P  # noqa: E402

COLS = "draft_id,build_index,on_play,won,user_game_win_rate_bucket,user_n_games_bucket,rank,deck_Bear,deck_Forest,sideboard_Bear"


def test_read_decks_counts_results_and_drops_odd_sizes():
    rows = ["d1,0,True,True,0.5,10,gold,23,17,1", "d1,0,False,False,0.5,10,gold,23,17,1", "d1,0,True,False,0.5,10,gold,23,17,1",
            "d2,0,True,True,0.5,10,gold,24,17,0", "d3,0,True,True,0.5,10,gold,23,17,0"]
    got = G.read_decks([COLS] + rows, left_out=["d3"])
    assert got == {"d1:0": [{"Bear": 23, "Forest": 17}, ["0.5", "10", "gold"], [1, 2, 0, 1]]}


def fake(n=6000, k=3, seed=0, slope=(0.3, 0.0, -0.2)):
    rng = np.random.default_rng(seed)
    D = object.__new__(G.Decks)
    D.half, D.draft = 1 + rng.integers(0, 2, n), np.arange(n)
    D.facts = rng.normal(size=(n, k))
    D.names = [f"f{i}" for i in range(k)]
    D.player = np.zeros((n, 0))
    p = G.expit(D.facts @ np.array(slope))
    w = rng.binomial(3, p[:, None], (n, 2))
    D.cells = np.column_stack([w[:, 0], np.full(n, 3), w[:, 1], np.full(n, 3)]).astype(float)
    return D


def test_fit_finds_the_slopes_and_its_errors_are_right():
    D = fake()
    b, V, p = D.fit(1, D.facts, np.full(3, 1e-3))
    assert np.allclose(b[:3], (0.3, 0.0, -0.2), atol=4 * np.sqrt(np.diag(V)).max())
    zs = [(lambda b, V, _: b[0] / V[0, 0] ** 0.5)(*D.fit(1, D.facts, np.full(3, 1e-3), cells=D.dealt(1, i))) for i in range(60)]
    assert abs(np.mean(zs)) < 0.5 and 0.7 < np.std(zs) < 1.3


def test_dealing_leaves_the_other_half_alone():
    D = fake()
    c = D.dealt(1, 3)
    assert (c[D.half == 2] == D.cells[D.half == 2]).all() and not (c[D.half == 1] == D.cells[D.half == 1]).all()
    assert c.sum() == D.cells.sum()


def test_reading_is_the_slopes_times_the_mean_change():
    z = np.array([[1.0, 0.0], [3.0, 0.0]])
    V = np.diag([0.01, 0.01])
    m, se = R.reading([(z, np.array([0.1, 9.0]), V, 0.5), (z, np.array([0.3, 9.0]), V, 0.5)])
    assert m == pytest.approx(25 * 2 * 0.2)
    each = 25 * np.array([0.1, 0.3, 0.3, 0.9])
    assert se == pytest.approx(np.sqrt(2 * (0.5 * 25 * 2 * 0.1) ** 2 + each.var(ddof=1) / 4))


def result(ship, gen, bare=None, se=0.05):
    r = {P.SHIP: [ship, se], P.GEN: [gen, se]}
    return {"readings": {g: r for g in P.GRADERS},
            "without players": {g: {P.SHIP: [ship if bare is None else bare, se]} for g in P.GRADERS}}


@pytest.mark.parametrize("ltr,neo,eoe,want", [
    ((0.8, 0.4), (0.6, 0.3), (0.3, 0.0), "WORKS"),
    ((0.8, 0.4, 0.0), (0.6, 0.3), (0.3, 0.0), "WORKS, WEAKLY"),
    ((0.8, 0.4, 1.7), (0.6, 0.3), (0.3, 0.0), "WORKS, WEAKLY"),
    ((0.8, 0.4), (0.6, 0.3), (0.9, 0.5), "WORKS, BUT NOT FOR THE REASON GIVEN"),
    ((0.8, 0.4), (0.2, 0.3), (0.3, 0.0), "NOT SETTLED"),
    ((0.8, 0.02), (0.6, 0.3), (0.3, 0.0), "DROP IT"),
    ((0.1, 0.4), (0.6, 0.3), (0.3, 0.0), "DROP IT"),
])
def test_verdict(ltr, neo, eoe, want):
    assert P.verdict({"LTR": result(*ltr), "NEO": result(*neo), "EOE": result(*eoe)})[0] == want


def test_the_general_arm_reads_a_deck_as_judge_c_does():
    """arms.weights is judge C's own arithmetic, up to its intercept."""
    import arms

    with open(os.path.join(G.KIT_JUDGES, "C.json"), encoding="utf-8") as f:
        c = json.load(f)
    w, at_mean = arms.weights(c)
    x = np.array(c["mu"]) + np.linspace(-1, 1, len(c["mu"])) * np.array(c["sd"])
    want = ((x - np.array(c["mu"])) / np.array(c["sd"])) @ np.array(c["beta"])
    assert sum(w[k] * v for k, v in zip(c["columns"], x)) - at_mean == pytest.approx(want)
