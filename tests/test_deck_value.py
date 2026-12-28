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
    fillers = make_fillers(DECK_SPELLS, metrics)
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


@pytest.mark.parametrize("taken", [0, 8, 41])
def test_marginal_values_pad_every_pool_with_a_deck_of_fillers(metrics, taken):
    pool = pool_of(["R"], taken)
    pick = card("Bolt", ["R"], 62.0, cmc=1)
    fillers = make_fillers(DECK_SPELLS, metrics)
    expected = pool_value(pool + [pick], metrics, fillers) - pool_value(
        pool, metrics, fillers
    )
    assert marginal_values([pick], pool, metrics)["Bolt"] == pytest.approx(expected)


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


TEMPLE = {
    "name": "Temple",
    "types": ["Land"],
    "colors": ["W"],
    "mana_cost": "",
    "cmc": 0,
    "tags": [],
    "oracle_text": "{T}: Add {W}.\n{3}{W}, {T}: Put a +1/+1 counter on each creature you control.",
    "deck_colors": {"All Decks": {"gihwr": 60.0, "iwd": 6.0}},
}


def test_a_strong_land_adds_its_points_to_the_deck(metrics):
    pool = pool_of(["W"], 12) + pool_of(["U"], 11)
    ordinary = {**TEMPLE, "name": "Plain Land", "deck_colors": {"All Decks": {"gihwr": 60.0, "iwd": 0.0}}}
    values = marginal_values([TEMPLE, ordinary], pool, metrics)
    points = deck_value.strong_land_points(TEMPLE, ["W", "U"])
    assert points > 1
    assert values["Temple"] == pytest.approx(0.80 * points)
    assert values["Plain Land"] == pytest.approx(0.0)


def test_only_lands_a_mono_colored_pool_can_use_add_value(metrics):
    """The quick builders also try white with a second color, and put a land of
    that color in the deck though no spell asks for it."""
    def strong(name, text):
        return {**TEMPLE, "name": name, "colors": [], "oracle_text": text}

    blue = strong("Sanctum", "{T}: Add {U}.\n{3}{U}, {T}: Draw a card.")
    fetch = strong("Fetch", "{1}, {T}: Search your library for a Plains or Island card.")
    utility = strong("Utility", "{T}: Add {C}.\n{4}, {T}: Draw a card.")
    values = marginal_values([TEMPLE, blue, fetch, utility], pool_of(["W"], 23), metrics)
    assert values["Sanctum"] == pytest.approx(0.0)
    assert values["Fetch"] == pytest.approx(0.0)
    for card in (TEMPLE, utility):
        points = deck_value.strong_land_points(card, ["W"])
        assert points > 0
        assert values[card["name"]] == pytest.approx(0.80 * points)


def test_each_copy_of_a_strong_land_counts(metrics):
    deck = pool_of(["W"], 12) + pool_of(["U"], 11)
    one = deck_value._strong_land_score(deck + [TEMPLE], ["W", "U"])
    assert one > 0
    assert deck_value._strong_land_score(
        deck + [{**TEMPLE, "count": 2}], ["W", "U"]
    ) == pytest.approx(2 * one)


def test_strong_lands_add_nothing_to_three_color_decks(metrics):
    deck = pool_of(["W"], 8) + pool_of(["U"], 8) + pool_of(["B"], 7) + [TEMPLE]
    assert deck_value._strong_land_score(deck, ["W", "U", "B"]) == 0.0
