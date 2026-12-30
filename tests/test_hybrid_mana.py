"""Hybrid symbols offer alternative payments, never conjunctive colors."""

from collections import Counter
from unittest.mock import Mock

import pytest

from src.advisor.engine import DraftAdvisor
from src.advisor.mana_base import calculate_dynamic_mana_base, is_castable, get_strict_colors
from src.mana_cost import assign_mana_colors, mana_color_demand
from src.advisor import deck_builder as db
from src.configuration import Configuration


def spell(name, cost, colors, cmc=3, wr=55.0):
    return {"name": name, "mana_cost": cost, "colors": colors, "cmc": cmc,
            "types": ["Creature"], "deck_colors": {"All Decks": {"gihwr": wr}}}


@pytest.fixture
def metrics():
    result = Mock()
    result.get_metrics.return_value = (55.0, 4.0)
    return result


@pytest.mark.parametrize("cost,colors,plain_cost", [
    ("{2}{G/U}", ["G", "U"], "{2}{G}"),
    ("{2}{U/G}", ["U", "G"], "{2}{G}"),
    ("{2/U}", ["U"], "{2}"),
])
@pytest.mark.parametrize("pack", [1, 2, 3])
def test_payable_hybrid_gets_same_lane_treatment(metrics, cost, colors, plain_cost, pack):
    advisor = DraftAdvisor(metrics, [])
    advisor.main_colors = ["G", "R"]
    hybrid = spell("Hybrid", cost, colors)
    plain = spell("Plain", plain_cost, ["G"] if "G" in plain_cost else [])
    assert is_castable(hybrid, ["G", "R"])
    recs = {r.card_name: r for r in advisor.evaluate_pack([hybrid, plain], 10, pack)}
    assert recs["Hybrid"].contextual_score == recs["Plain"].contextual_score


@pytest.mark.parametrize("cost,off_color_pips", [
    ("{2}{G/U}", 0),       # payable hybrid is on-lane
    ("{2}{U/R}", 1),
    ("{G/U}{B}", 1),       # an on-lane hybrid cannot excuse a black pip
    ("", 1),               # no printed cost: the pip count is unknown, so one
    ("{U}{R}", 2),         # genuine gold requires both colors
    ("{U/R}{U/R}", 2),
])
@pytest.mark.parametrize("fixing_count", [0, 1, 2, 3])
def test_off_color_pips_are_counted_per_symbol(metrics, cost, off_color_pips, fixing_count):
    advisor = DraftAdvisor(metrics, [])
    advisor.main_colors = ["W", "G"]
    advisor.pool_metrics["fixing_count"] = fixing_count
    colors = list({p for p in cost if p in "WUBRG"}) or ["U", "R"]
    card = spell("Splash", cost, colors)
    if not off_color_pips:
        expected = (1.0, "")
    elif off_color_pips >= 2 and fixing_count < 2:
        expected = (0.01, DraftAdvisor.DOUBLE_PIP_REASON)
    else:
        expected = (DraftAdvisor.OFF_COLOR_MULTIPLIER, "Off-Color")
    for pack in (2, 3):
        assert advisor._calculate_castability_v5(card, pack) == expected


def test_two_brid_does_not_force_an_off_color_basic():
    spells = [spell("Green", "{2}{G}", ["G"])] * 15
    spells += [spell("Optional blue", "{2/U}", ["U"], cmc=2)] * 8
    lands = calculate_dynamic_mana_base(spells, [], ["G"], 17)
    assert Counter(c["name"] for c in lands) == {"Forest": 17}


def test_hybrid_only_color_cover_is_order_independent():
    a = spell("A", "{W/U}", ["W", "U"], 1)
    b = spell("B", "{U/B}", ["U", "B"], 1)
    assert get_strict_colors([a, b]) == ["U"]
    assert get_strict_colors([b, a]) == ["U"]


def test_builder_does_not_label_or_penalize_a_hybrid_as_a_third_color(metrics, monkeypatch):
    pool = [spell(f"Red {i}", "{2}{R}", ["R"]) for i in range(19)]
    pool += [spell(f"Hybrid {i}", "{2}{G/U}", ["G", "U"]) for i in range(4)]
    monkeypatch.setattr(db, "identify_top_pairs", lambda *a: [["R", "G"]])
    monkeypatch.setattr(db, "build_variant_consistency", lambda *a: pool)
    monkeypatch.setattr(db, "build_variant_curve", lambda *a: [])
    monkeypatch.setattr(db, "build_variant_greedy", lambda *a: ([], None))
    monkeypatch.setattr(db, "build_variant_soup", lambda *a: ([], []))
    monkeypatch.setattr(db, "simulate_deck", lambda *a, **kw: None)
    db.clear_deck_cache()
    try:
        builds = db.suggest_deck(pool, metrics, Configuration())
    finally:
        db.clear_deck_cache()
    assert len(builds) == 1
    data = next(iter(builds.values()))
    assert set(data["colors"]) == {"G", "R"}
    assert set(data["identity_colors"]) == {"G", "R"}
    assert "Greedy Mana Strain" not in data["breakdown"]
    # Priced as a two-color deck: no color term at all.
    for note in ("Splash", "Three Colors", "Four+ Colors"):
        assert note not in data["breakdown"]


def test_greedy_builder_accepts_one_supported_hybrid_splash(metrics):
    pool = [spell(f"Green {i}", "{2}{G}", ["G"], wr=56.0) for i in range(23)]
    pool += [spell("Hybrid bomb", "{2}{U/R}", ["U", "R"], wr=68.0)]
    pool += [{"name": "Red fixer", "types": ["Land"], "colors": ["R"],
              "tags": ["fixing_ramp"], "text": "{T}: Add {R}."}]
    deck, splash = db.build_variant_greedy(pool, ["W", "G"], metrics)
    assert splash == "R"
    assert any(c["name"] == "Hybrid bomb" for c in deck)


def test_hybrid_helpers_do_not_change_card_colors():
    card = spell("Hybrid", "{G/U}", ["G", "U"], 1)
    assert is_castable(card, ["G"])
    assert mana_color_demand([card], ["G"])["U"] == 0
    assert card["colors"] == ["G", "U"]


def test_hybrid_demand_is_invariant_to_stacking_and_order():
    a = spell("A", "{W/U}", ["W", "U"], 1)
    b = spell("B", "{U/B}", ["U", "B"], 1)
    assert mana_color_demand([dict(a, count=4), b]) == mana_color_demand([b, a, a, a, a])
    assert mana_color_demand([a, b]) == {"W": 0, "U": 2, "B": 0, "R": 0, "G": 0}


def test_hybrid_is_paid_with_a_deck_color_before_a_splash_color():
    # More solid red pips than blue must not pull {U/R} onto the splash.
    blue = spell("Blue", "{U}{U}{U}", ["U"])
    splash = dict(spell("Splash", "{R}{R}", ["R"]), count=2)
    hybrid = spell("Hybrid", "{U/R}", ["U", "R"], 1)
    assert assign_mana_colors([blue, splash, hybrid], ["W", "U"])[2] == ("U",)


@pytest.mark.parametrize("cost", ["{U/P}", "{2/U}"])
def test_optional_symbols_still_ask_for_sources_of_a_deck_color(cost):
    spells = [spell("White", "{2}{W}", ["W"])] * 12
    spells += [spell("Blue", cost, ["U"], cmc=2)] * 10
    assert mana_color_demand(spells, ["W", "U"])["U"] == 10
    lands = Counter(c["name"] for c in calculate_dynamic_mana_base(spells, [], ["W", "U"], 17))
    assert lands["Island"] > 0 and lands["Plains"] > 0


def test_greedy_never_splashes_two_off_color_symbols(metrics):
    pool = [spell(f"Green {i}", "{2}{G}", ["G"], wr=56.0) for i in range(23)]
    pool += [spell("Red bomb", "{3}{R}{R}", ["R"], cmc=5, wr=68.0)]
    pool += [{"name": f"Red fixer {i}", "types": ["Land"], "colors": ["R"],
              "tags": ["fixing_ramp"], "text": "{T}: Add {R}."} for i in range(2)]
    assert db.build_variant_greedy(pool, ["W", "G"], metrics) == (None, "")
    pool[23] = spell("Red bomb", "{4}{R}", ["R"], cmc=5, wr=68.0)
    assert db.build_variant_greedy(pool[:-1], ["W", "G"], metrics)[1] == "R"
