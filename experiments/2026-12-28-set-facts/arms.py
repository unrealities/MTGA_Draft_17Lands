"""The advisors compared (PROTOCOL.md). SET_FITS names games_fit.py's file for the set.

Value to the deck rates a pool's quick builds by the deck score. Two arms rate them
by a linear fit on the deck's facts instead: judge C's, from 19 sets, or one from
this set's own games. The advisor uses only how the values in a pack compare, so
the scale of a fit doesn't matter.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
KIT = os.path.join(HERE, "..", "..", "Tools", "Experiments")
sys.path.insert(0, KIT)
from experiment import Arm, Experiment, Rule, Variant  # noqa: E402

SETS = ("LTR", "SNC", "EOE", "NEO")
DRAFTS = 1000
READERS = {}


class Reader:
    """What judges.spell_facts needs, on the ratings the advisor sees."""

    def __init__(self, metrics):
        from src.card_utils import get_functional_cmc
        from src.mana_cost import color_requirements

        self.metrics, self.mean = metrics, metrics.get_metrics("All Decks", "gihwr")[0]
        self.get_functional_cmc, self.color_requirements = get_functional_cmc, color_requirements

    @staticmethod
    def gihwr(card):
        return float(card.get("deck_colors", {}).get("All Decks", {}).get("gihwr", 0.0) or 0.0)


def reader(metrics):
    got = READERS.get(id(metrics))
    if got is None or got.metrics is not metrics:
        got = READERS[id(metrics)] = Reader(metrics)
    return got


def facts(deck, score, metrics):
    """{fact: value} of a build, the ones judge C reads."""
    from judges import composition, spell_facts, split

    app = reader(metrics)
    spells, _ = split([{**c, "count": c.get("count", 1)} for c in deck])
    n = dict.fromkeys(("creatures", "removal", "early", "heavy"), 0.0)
    for c in spells:
        creature, removal = "Creature" in c.get("types", []), "removal" in c.get("tags", [])
        cmc = app.get_functional_cmc(c)
        n["creatures"] += c["count"] * creature
        n["removal"] += c["count"] * removal
        n["early"] += c["count"] * (cmc <= 2 and (creature or removal))
        n["heavy"] += c["count"] * (cmc >= 5)
    return {"score": score - 75.0, **composition(n), **spell_facts(app, spells)}


def weights(spec):
    """({fact: log odds a unit}, their sum at the fit's mean deck)."""
    w = {c: b / s for c, b, s in zip(spec["columns"], spec["beta"], spec["sd"])}
    return w, sum(w[c] * m for c, m in zip(spec["columns"], spec["mu"]))


def general(metrics):
    return "C"


def of_set(metrics):
    """The fit on the results of the half whose ratings the advisor sees."""
    hits = [k for k in ("1", "2") if abs(FITS[k]["mean"] - reader(metrics).mean) < 1e-9]
    if len(hits) != 1:
        raise SystemExit(f"these ratings aren't one of the fits' halves: {hits}")
    return hits[0]


FITS = {}


def load():
    with open(os.path.join(KIT, "judges", "C.json"), encoding="utf-8") as f:
        FITS["C"] = json.load(f)
    with open(os.environ["SET_FITS"], encoding="utf-8") as f:
        FITS.update(json.load(f)["fits"])


def measure(which):
    """score_build's stand-in inside value to the deck."""

    def score(deck, *args, **kwargs):
        from src.advisor.deck_builder import score_build

        if not FITS:
            load()
        got = score_build(deck, *args, **kwargs)
        metrics = args[2] if len(args) > 2 else kwargs["metrics"]
        try:
            w, at_mean = weights(FITS[which(metrics)])
            f = facts(deck, got[0], metrics)
            log_odds = sum(v * f[c] for c, v in w.items()) - at_mean
        except Exception as e:  # the advisor would go on without value to the deck
            raise SystemExit(f"set-facts measure failed: {e!r}") from e
        return (75.0 + 40.0 * log_odds, *got[1:])

    return Variant(settings={"src.advisor.deck_value.score_build": score})


def win_rate_only(app, pack, pool, pack_no, pick_no):
    return {c["name"].strip(): app.gihwr(c) for c in pack}


EXPERIMENT = Experiment(
    on="drafts",
    units=dict.fromkeys(SETS, DRAFTS),
    arms=(
        Arm("shipped"),
        Arm("general", draft=measure(general)),
        Arm("set-facts", draft=measure(of_set)),
        Arm("gihwr-only", draft=Variant(call=win_rate_only)),  # known worse
    ),
    rules=(Rule("C", at_least=0.0),),  # not used: the rule is in set_report.py
)
