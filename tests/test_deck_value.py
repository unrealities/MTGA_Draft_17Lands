"""
tests/test_deck_value.py
Value to the deck: fillers, the pool's best quick build, and each card's margin.
"""

from unittest.mock import MagicMock

import pytest

from src.advisor import deck_value
from src.advisor.deck_builder import build_variant_soup, score_build
from src.advisor.deck_value import (
    DECK_SPELLS,
    filler_count,
    make_fillers,
    marginal_values,
    pool_value,
)


@pytest.fixture
def metrics():
    m = MagicMock()
    m.get_metrics.return_value = (55.0, 4.0)
    return m


def card(name, colors, gihwr, cmc=2, cost=None, types=None):
    return {
        "name": name,
        "types": types or ["Creature"],
        "colors": colors,
        "mana_cost": cost or "{1}" + "".join(f"{{{c}}}" for c in colors),
        "cmc": cmc,
        "tags": [],
        "deck_colors": {"All Decks": {"gihwr": gihwr}},
    }


def pool_of(colors, n, gihwr=57.0):
    return [card(f"{''.join(colors)} {i}", colors, gihwr) for i in range(n)]


def test_filler_count_fades_from_a_deck_to_none():
    assert filler_count(0) == 22
    assert filler_count(14) == 15
    assert filler_count(28) == 7
    assert filler_count(41) == 0
    assert filler_count(60) == 0  # sealed pools and long drafts: no padding


def test_fillers_are_average_colorless_creatures(metrics):
    fillers = make_fillers(3, metrics)
    assert len({f["name"] for f in fillers}) == 3
    assert all(f["colors"] == [] and f["cmc"] == 3 for f in fillers)
    assert all(f["deck_colors"]["All Decks"]["gihwr"] == 55.0 for f in fillers)


def test_fillers_fall_back_without_set_data():
    m = MagicMock()
    m.get_metrics.return_value = (0.0, 0.0)
    fillers = make_fillers(1, m)
    assert fillers[0]["deck_colors"]["All Decks"]["gihwr"] == (
        deck_value.FILLER_GIHWR_FALLBACK
    )


def test_pool_value_of_fillers_alone_is_their_soup_deck(metrics):
    fillers = make_fillers(DECK_SPELLS, metrics)
    deck, colors = build_variant_soup(fillers, metrics)
    expected = score_build(deck, colors[:3] or ["All Decks"], DECK_SPELLS, metrics)
    assert pool_value([], metrics, fillers) == pytest.approx(expected[0])


def test_pool_value_is_zero_for_nothing(metrics):
    assert pool_value([], metrics) == 0.0


def test_pool_value_rises_with_better_cards(metrics):
    fillers = make_fillers(filler_count(10), metrics)
    weak = pool_value(pool_of(["W"], 5, 56.0) + pool_of(["U"], 5, 56.0), metrics, fillers)
    strong = pool_value(
        pool_of(["W"], 5, 60.0) + pool_of(["U"], 5, 60.0), metrics, fillers
    )
    assert strong > weak


def test_marginal_values_rank_quality_and_color_fit(metrics):
    pool = pool_of(["W"], 6) + pool_of(["U"], 6)
    pack = [
        card("Good On-Color", ["W"], 61.0),
        card("Good Off-Color", ["B"], 61.0),
        card("Weak On-Color", ["U"], 52.0),
        card("Good On-Color", ["W"], 61.0),  # a duplicate is valued once
    ]
    values = marginal_values(pack, pool, metrics)
    assert list(values) == ["Good On-Color", "Good Off-Color", "Weak On-Color"]
    assert values["Good On-Color"] > values["Good Off-Color"]
    assert values["Good On-Color"] > values["Weak On-Color"]
    assert values["Good On-Color"] > 0


def test_marginal_values_are_differences_from_the_pool(metrics):
    pool = pool_of(["R"], 8)
    pick = card("Bolt", ["R"], 62.0, cmc=1)
    fillers = make_fillers(filler_count(len(pool)), metrics)
    expected = pool_value(pool + [pick], metrics, fillers) - pool_value(
        pool, metrics, fillers
    )
    assert marginal_values([pick], pool, metrics)["Bolt"] == pytest.approx(expected)


def test_marginal_values_at_the_last_pick_use_no_fillers(metrics):
    pool = pool_of(["G"], 20) + pool_of(["B"], 21)
    pick = card("Last", ["G"], 60.0)
    expected = pool_value(pool + [pick], metrics) - pool_value(pool, metrics)
    assert marginal_values([pick], pool, metrics)["Last"] == pytest.approx(expected)


def test_marginal_values_of_an_empty_pack(metrics):
    assert marginal_values([], pool_of(["W"], 3), metrics) == {}


def test_stacks_match_single_copies_and_a_pick_adds_one(metrics):
    green = card("Elf", ["G"], 56.0)
    bomb = card("Rare", ["G"], 62.0)
    singles = [green] * 23
    stack = [{**green, "count": 23}]
    assert pool_value(stack + [bomb], metrics) == pytest.approx(
        pool_value(singles + [bomb], metrics)
    )
    assert marginal_values([{**bomb, "count": 2}], stack, metrics) == pytest.approx(
        marginal_values([bomb], singles, metrics)
    )


def test_tier_grade_contributes_to_deck_value_when_card_lacks_data(metrics):
    pool = pool_of(["G"], 23, 55.0)
    rare = card("New Rare", ["G"], 0.0)
    tier = MagicMock()
    tier.ratings = {"New Rare": MagicMock(rating="A+")}
    values = marginal_values([rare], pool, metrics, {"expert": tier})
    assert values["New Rare"] > 0
