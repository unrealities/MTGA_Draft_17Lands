import os
import subprocess
import sys

import pytest

import c_value
import headroom_report as rep
import heads

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..")


class Metrics:
    def get_metrics(self, colors, field):
        return 55.0, 4.0


def card(name, wr=55.0, cost="{1}{W}", cmc=2, types=("Creature",), count=1, tags=()):
    return {"name": name, "mana_cost": cost, "cmc": cmc, "types": list(types), "colors": ["W"], "tags": list(tags),
            "count": count, "deck_colors": {"All Decks": {"gihwr": wr}}}


def deck(wr=55.0):
    return [card(f"C{i}", wr) for i in range(16)] + [card(f"S{i}", wr, "{3}{W}", 4, ("Sorcery",)) for i in range(7)] + [
        {"name": "Plains", "types": ["Land", "Basic"], "colors": ["W"], "count": 17}]


def test_points_is_the_frozen_judge_on_the_score_scale():
    from frozen import Judge

    judge = Judge(c_value.C)
    f = [c_value.facts(deck(wr), s, Metrics()) for wr, s in ((55.0, 75.0), (58.0, 80.0))]
    assert set(f[0]) == set(judge.columns)
    parts = judge.part(f)
    got = [c_value.points(deck(wr), s, Metrics()) for wr, s in ((55.0, 75.0), (58.0, 80.0))]
    unit = judge.beta[0] / judge.sd[0]
    assert got == pytest.approx([75 + p / unit for p in parts])
    assert got[1] > got[0]


def test_facts_count_cards_as_the_grader_does():
    d = deck() + [card("Kill", cost="{W}", cmc=1, types=("Instant",), tags=("removal",), count=2)]
    f = c_value.facts(d, 75.0, Metrics())
    assert (f["creatures"], f["removal"], f["early"], f["heavy"]) == (16, 2, 18, 0)
    assert f["score"] == 0.0 and f["cmc1"] == 2


def app_texts():
    """The two files at the measured app copy, if this clone has the commit."""
    out = {}
    for name in (heads.ENGINE, heads.VALUE):
        r = subprocess.run(["git", "show", f"{SHA}:src/advisor/{name}"], cwd=ROOT, capture_output=True, text=True)
        if r.returncode:
            pytest.skip("the app copy isn't in this clone; the workflow's Build step checks the edits")
        out[name] = r.stdout
    return out


SHA = "a2b353d21f6d0185c989d927943731e9b1977954"


@pytest.mark.parametrize("head", list(heads.HEADS))
def test_each_head_applies_and_compiles(head):
    for name, text in heads.edit(app_texts(), head).items():
        compile(text, name, "exec")


def test_the_verdict_follows_the_registered_lines():
    ok = (0.1, 0.03)
    assert rep.headroom((0.05, 0.02), (0.08, 0.02), ok).startswith("little")
    assert rep.headroom((0.35, 0.02), (0.60, 0.02), ok).startswith("headroom")
    assert rep.headroom((0.35, 0.02), (0.60, 0.02), (-0.2, 0.03)).startswith("in between")
    assert rep.headroom((0.05, 0.02), (0.35, 0.02), ok).startswith("in between")
    assert rep.headroom((0.2, 0.02), (0.2, 0.02), ok).startswith("in between")
