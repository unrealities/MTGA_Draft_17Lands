"""Deck facts and the judges that turn them into a game win rate.

Every deck is graded from its cards alone, the same way whichever arm built it:
its two main colors are the two its spells ask for most, any others are a splash,
and missing spells are charged against the pool's own size, as Suggest Deck does.

"deck score" is the app's own score on its win-rate scale. C and C+ are logistic
fits on 1.07 million drafters' decks from 19 sets. Both read the deck score, its
composition and its spells; C+ reads its lands too. Their files hold the
coefficients and where they came from. A judge's lean toward its own kind of deck
is no evidence: never count one that also picked the deck as independent.
"""

import json
import math
import os
from collections import Counter

import numpy as np

COLORS = "WUBRG"
HERE = os.path.dirname(os.path.abspath(__file__))


def composition(c):
    """Terms from the advisor's counts of creatures, removal, early and heavy spells."""
    return {
        "creatures": c["creatures"],
        "creatures_short": max(0.0, 13 - c["creatures"]),
        "removal": c["removal"],
        "removal_short": max(0.0, 3 - c["removal"]),
        "removal_past_6": max(0.0, c["removal"] - 6),
        "early": c["early"],
        "early_short": max(0.0, 7 - c["early"]),
        "heavy": c["heavy"],
        "heavy_past_4": max(0.0, c["heavy"] - 4),
    }


def split(deck):
    """(spells, lands) of a deck's card dicts."""
    land = lambda c: "Land" in c.get("types", [])
    return [c for c in deck if not land(c)], [c for c in deck if land(c)]


def symbols(app, card):
    """The card's colored symbols, each the set of colors that can pay it."""
    return [frozenset(c for c in options if c in COLORS) for options in app.color_requirements(card)]


def spell_colors(app, spells):
    """The deck's colors by how many spells need them, most first, ties in WUBRG order."""
    need = Counter()
    for c in spells:
        for color in {next(iter(s)) for s in symbols(app, c) if len(s) == 1}:
            need[color] += c["count"]
    return sorted(need, key=lambda color: (-need[color], COLORS.index(color)))


def spell_facts(app, spells):
    mean, std = app.metrics.get_metrics("All Decks", "gihwr")
    mean, std = (mean if mean > 0 else 54.0), (std if std > 0 else 4.0)
    order = spell_colors(app, spells)
    top2, n = set(order[:2]), sum(c["count"] for c in spells)
    z, curve, f = [], Counter(), Counter()
    cmc_sum = max_pips = 0.0
    for c in spells:
        k, rating = c["count"], app.gihwr(c)
        if rating > 0:
            z += [(rating - mean) / std] * k
        else:
            f["q_unrated"] += k
        cmc = app.get_functional_cmc(c)
        cmc_sum += cmc * k
        curve[min(max(cmc, 1), 6)] += k
        f["noncreature"] += k * ("Creature" not in c.get("types", []))
        f["fixing_spells"] += k * ("fixing_ramp" in c.get("tags", []))
        pips = symbols(app, c)
        outside = sum(1 for s in pips if not s & top2)  # the top two colors can't pay these
        f["off2_spells"] += k * bool(outside)
        f["off2_pips"] += k * outside
        f["pips_top2"] += k * (len(pips) - outside)
        most = max(Counter(next(iter(s)) for s in pips if len(s) == 1).values(), default=0)
        max_pips = max(max_pips, most)
        f["cheap_double"] += k * (cmc <= 3 and most >= 2)
    z.sort(reverse=True)
    average = lambda xs: sum(xs) / max(1, len(xs))
    m = average(z)
    return {
        "q_mean": m, "q_sd": average([(x - m) ** 2 for x in z]) ** 0.5,
        "q_top3": average(z[:3]), "q_bottom3": average(z[-3:]),
        "q_max": z[0] if z else 0.0, "q_min": z[-1] if z else 0.0,
        "q_bombs": sum(x >= 1.5 for x in z), "q_weak": sum(x <= -1.0 for x in z),
        **{f"cmc{i}": curve[i] for i in range(1, 7)},
        "cmc_mean": cmc_sum / max(1, n), "n_colors": len(order), "max_pips": max_pips,
        **{k: f[k] for k in ("q_unrated", "noncreature", "fixing_spells", "off2_spells", "off2_pips",
                             "pips_top2", "cheap_double")},
    }


def land_facts(app, spells, lands):
    order = spell_colors(app, spells)
    top2, others = order[:2], order[2:]
    sources, f = Counter(), Counter()
    for c in lands:
        k, colors = c["count"], {x for x in c.get("colors", []) if x in COLORS}
        f["lands"] += k
        f["basics"] += k * ("Basic" in c.get("types", []))
        f["duals"] += k * (len(colors) > 1)
        for x in colors:
            sources[x] += k
    s = sorted((sources[x] for x in top2), reverse=True) + [0, 0]
    return {
        "lands": f["lands"], "basics": f["basics"], "nonbasics": f["lands"] - f["basics"], "duals": f["duals"],
        "src_small": s[1] if len(top2) > 1 else s[0], "src_large": s[0],
        "src_off2": sum(sources[x] for x in others),
        "src_short": sum(max(0, 7 - sources[x]) for x in top2) + sum(max(0, 3 - sources[x]) for x in others),
    }


def deck_facts(app, cards, pool_size):
    """{fact: value} for {card name: copies}, or None if a card has no data.

    app is DeckScoreFit's features.App on the ratings to grade with. score is the
    deck score less its base."""
    from src.advisor.deck_builder import active_deck_colors
    from src.mana_cost import mana_color_demand

    deck = app.deck(cards)
    if deck is None:
        return None
    spells, lands = split(deck)
    colors = active_deck_colors(mana_color_demand(spells))
    features = app.scorer.deck_features(deck, list(colors), pool_size, app.metrics, splash_colors=list(colors[2:]))
    if features is None:
        return None
    score = sum(app.scorer.WEIGHTS[k] * v for k, v in features.items() if k in app.scorer.WEIGHTS)
    counts = app.rule_counts(deck, [], [])
    return {"score": score, **composition({k: float(counts[k]) for k in ("creatures", "removal", "early", "heavy")}),
            **spell_facts(app, spells), **land_facts(app, spells, lands)}


class DeckScore:
    """The app's deck score on its own win-rate scale."""

    name = "deck score"

    def __init__(self, scorer):
        self.scorer = scorer

    def win(self, facts):
        s = self.scorer
        return np.array([100 / (1 + math.exp(-s.WIN_LOG_ODDS_AT_BASE - f["score"] * s.WIN_LOG_ODDS_PER_POINT))
                         for f in facts])


class Judge:
    """A judge from its JSON file: a linear fit, or a LightGBM model if lightgbm is installed."""

    def __init__(self, name_or_path):
        path = name_or_path if name_or_path.endswith(".json") else os.path.join(HERE, "judges", f"{name_or_path}.json")
        with open(path, encoding="utf-8") as f:
            self.spec = json.load(f)
        if self.spec.get("format") != 1 or self.spec["kind"] not in ("linear", "boost"):
            raise ValueError(f"unknown judge format in {path}")
        self.name, self.columns = self.spec["name"], self.spec["columns"]
        self.booster = None
        if self.spec["kind"] == "boost":
            import lightgbm

            self.booster = lightgbm.Booster(model_str=self.spec["model"])

    def win(self, facts):
        """Expected game win rate, in points, of each deck's facts."""
        x = np.array([[f[c] for c in self.columns] for f in facts], dtype=float).reshape(len(facts), len(self.columns))
        if self.booster is not None:
            part = self.booster.predict(x, raw_score=True)
        else:
            part = ((x - np.array(self.spec["mu"])) / np.array(self.spec["sd"])) @ np.array(self.spec["beta"])
        return 100 / (1 + np.exp(-(self.spec["c0"] + part)))
