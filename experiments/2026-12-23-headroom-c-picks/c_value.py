"""Judge C as the measure of a deck inside value to the deck (PROTOCOL.md).

points(deck, score, metrics) is the frozen judge C's reading of a deck in deck
score points: 75 for C's average deck, and one point is worth what one point of
deck score is worth to C. The facts are judge3's and grade.py's, on the ratings
the advisor sees. sim_replay.py puts this folder and the judges' on the path.
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
for d in ("2026-12-17-measurement", "2026-11-22-deck-value/judge2", "2026-11-22-deck-value"):
    sys.path.insert(0, os.path.join(HERE, "..", d))
from judge2 import TERMS, terms  # noqa: E402
from judge3 import spell_facts, split  # noqa: E402

import json  # noqa: E402

with open(os.path.join(HERE, "..", "2026-12-17-measurement", "frozen", "C.json"), encoding="utf-8") as f:
    C = json.load(f)
WEIGHTS = {c: b / s for c, b, s in zip(C["columns"], C["beta"], C["sd"])}
MEAN = sum(WEIGHTS[c] * m for c, m in zip(C["columns"], C["mu"]))
BASE = 75.0


class Reader:
    """What judge3's facts need from an app: the ratings and three helpers."""

    def __init__(self, metrics):
        from src.card_utils import get_functional_cmc
        from src.mana_cost import color_requirements

        self.metrics = metrics
        self.get_functional_cmc, self.color_requirements = get_functional_cmc, color_requirements

    @staticmethod
    def gihwr(card):
        return float(card.get("deck_colors", {}).get("All Decks", {}).get("gihwr", 0.0) or 0.0)


READERS = {}


def facts(deck, score, metrics):
    """{column: value} of judge C for a stacked deck and its deck score."""
    app = READERS.get(id(metrics))
    if app is None or app.metrics is not metrics:
        app = READERS[id(metrics)] = Reader(metrics)
    spells, _ = split([{**c, "count": c.get("count", 1)} for c in deck])
    count = {"creatures": 0.0, "removal": 0.0, "early": 0.0, "heavy": 0.0}
    for c in spells:
        creature, removal = "Creature" in c.get("types", []), "removal" in c.get("tags", [])
        cmc = app.get_functional_cmc(c)
        count["creatures"] += c["count"] * creature
        count["removal"] += c["count"] * removal
        count["early"] += c["count"] * (cmc <= 2 and (creature or removal))
        count["heavy"] += c["count"] * (cmc >= 5)
    t = terms(count)
    return {"score": score - BASE, **{k: t[k] for k in TERMS}, **spell_facts(app, spells)}


def points(deck, score, metrics):
    f = facts(deck, score, metrics)
    log_odds = sum(w * f[c] for c, w in WEIGHTS.items()) - MEAN
    return BASE + log_odds / WEIGHTS["score"]
