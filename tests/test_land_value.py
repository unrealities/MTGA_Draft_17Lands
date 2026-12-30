"""
tests/test_land_value.py
Strong lands: what a nonbasic land adds to a deck beyond an ordinary dual.
"""

import pytest

from src.advisor.land_value import strong_land_points

TEMPLE = "{T}: Add {W}.\n{3}{W}, {T}: Put a +1/+1 counter on each creature you control."
DUAL = "This land enters tapped.\n{T}: Add {W} or {U}."
UTILITY = "{T}: Add {C}.\n{4}, {T}: Draw a card."


def land(text, iwd=None, gihwr=58.0, **changes):
    stats = {"gihwr": gihwr}
    if iwd is not None:
        stats["iwd"] = iwd
    return {
        "name": "Test Land",
        "types": ["Land"],
        "colors": [],
        "mana_cost": "",
        "oracle_text": text,
        "deck_colors": {"All Decks": stats},
        **changes,
    }


@pytest.mark.parametrize(
    "text, iwd, points",
    [
        (TEMPLE, 6.0, 0.279 + 0.215 * (6.0 - 0.96) - 0.20),
        (UTILITY, 3.0, 0.222 + 0.251 * (3.0 - 0.38) - 0.20),
        (DUAL, 3.0, 0.177 + 0.114 * (3.0 - 0.74) - 0.20),
        (DUAL, 0.74, 0.0),  # an ordinary dual
        (TEMPLE, -3.0, 0.0),  # never below zero
    ],
)
def test_a_land_counts_for_what_it_adds_beyond_an_ordinary_one(text, iwd, points):
    assert strong_land_points(land(text, iwd), ["W", "U"]) == pytest.approx(points)


def test_an_unrated_land_gets_its_kinds_average():
    for card in (land(TEMPLE), land(TEMPLE, iwd=0.0, gihwr=0.0)):
        assert strong_land_points(card, ["W", "U"]) == pytest.approx(0.079)
    assert strong_land_points(land(DUAL), ["W", "U"]) == 0.0


def test_a_dual_with_one_of_the_decks_colors_counts_as_a_one_color_land():
    card = land(DUAL, 3.0)
    assert strong_land_points(card, ["W", "B"]) == pytest.approx(
        0.279 + 0.215 * (3.0 - 0.96) - 0.20
    )


def test_a_dual_is_worth_no_more_in_a_deck_of_one_of_its_colors():
    card = land(DUAL, 3.0)
    assert strong_land_points(card, ["W"]) == strong_land_points(card, ["W", "U"]) > 0


@pytest.mark.parametrize(
    "text, colors",
    [(TEMPLE, ["U"]), (TEMPLE, ["U", "B"]), (DUAL, ["B"]), (DUAL, ["B", "R"])],
)
def test_a_land_of_other_colors_gets_nothing(text, colors):
    assert strong_land_points(land(text, 6.0), colors) == 0.0


@pytest.mark.parametrize("colors", [["W"], ["W", "U"]])
def test_a_colorless_utility_land_counts_in_any_deck(colors):
    assert strong_land_points(land(UTILITY, 3.0), colors) == pytest.approx(
        0.222 + 0.251 * (3.0 - 0.38) - 0.20
    )


@pytest.mark.parametrize("colors", [["W"], ["W", "U"], ["W", "B"], ["B", "R"]])
@pytest.mark.parametrize(
    "text",
    [
        "{T}, Sacrifice this land: Search your library for a basic land card.",
        "{1}, {T}: Search your library for a Plains or Island card.",
    ],
)
def test_lands_that_fetch_a_basic_are_ordinary(text, colors):
    assert strong_land_points(land(text, 6.0), colors) == 0.0


def test_restricted_mana_does_not_make_a_land_a_dual():
    text = "{T}: Add {C}.\n{T}: Add one mana of any color. Spend this mana only to cast Dragons."
    assert strong_land_points(land(text, 3.0), ["W", "U"]) == pytest.approx(
        strong_land_points(land(UTILITY, 3.0), ["W", "U"])
    )


@pytest.mark.parametrize(
    "changes",
    [
        {"types": ["Creature"]},
        {"types": ["Land", "Basic"]},
        {"name": "Plains"},
        {"mana_cost": "{2}{W}"},  # a spell with a land on its back
    ],
)
def test_basics_and_spells_get_nothing(changes):
    assert strong_land_points(land(TEMPLE, 6.0, **changes), ["W", "U"]) == 0.0


def test_missing_text_and_stats_are_harmless():
    bare = {"name": "Odd Land", "types": ["Land"], "oracle_text": None}
    assert strong_land_points(bare, ["W"]) == pytest.approx(0.022)


def test_a_limit_on_another_ability_does_not_hide_the_colors_a_land_makes():
    any_color = "{T}: Add one mana of any color."
    sorcery = "\n{4}, {T}: Draw a card. Activate only as a sorcery."
    fixer = strong_land_points(land(any_color + sorcery, 4.0), ["W", "U"])
    assert fixer == strong_land_points(land(any_color, 4.0), ["W", "U"])
    assert fixer == pytest.approx(0.177 + 0.114 * (4.0 - 0.74) - 0.20)


def test_mana_of_any_color_with_a_spending_limit_counts_as_colorless():
    limited = "{T}: Add {C}.\n{T}: Add one mana of any color. Spend this mana only to cast creature spells."
    assert strong_land_points(land(limited, 4.0), ["W", "U"]) == strong_land_points(
        land(UTILITY, 4.0), ["W", "U"]
    )
