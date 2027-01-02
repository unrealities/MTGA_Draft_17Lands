"""
tests/test_card_rows.py
One card as a table row, checked without a window.
"""

import os
import subprocess
import sys

import pytest

from src import constants
from src.card_rows import IF_ABSENT, IF_UNRATED, CardRows
from src.configuration import Settings
from src.dataset import Dataset
from src.set_metrics import SetMetrics
from src.tier_list import Rating, TierList

PERCENTAGE = constants.RESULT_FORMAT_WIN_RATE
GRADE = constants.RESULT_FORMAT_GRADE
RATING = constants.RESULT_FORMAT_RATING

# 17Lands OTJ data from 2024-4-16 to 2024-5-3
OTJ_PREMIER_SNAPSHOT = os.path.join(
    constants.BASE_DIR, "tests", "data", "OTJ_PremierDraft_Data_2024_5_3.json"
)


class Metrics:
    """Mean and standard deviation by color; no spread for any other color."""

    def __init__(self, **colors):
        self.colors = {k.replace("_", " "): v for k, v in colors.items()}

    def get_metrics(self, color, field):
        return self.colors.get(color, (0.0, 0.0))


METRICS = Metrics(All_Decks=(54.0, 4.0), WU=(55.0, 3.0))


def settings(result_format=PERCENTAGE, card_colors_enabled=False):
    return Settings(result_format=result_format, card_colors_enabled=card_colors_enabled)


def cells(card, *fields, result_format=PERCENTAGE, metrics=METRICS, own=None, **options):
    rows = CardRows(settings(result_format), metrics, **options)
    return rows.row(card, list(fields), 0, own).values


def rated(own=(), **colors):
    return {"name": "X", "deck_colors": {k.replace("_", " "): v for k, v in colors.items()}, **dict(own)}


def test_the_cards_own_columns():
    card = {
        "name": "Bear", "count": 3, "cmc": 2, "mana_cost": "{W/U}{U}", "colors": ["W", "U"],
        "types": ["Artifact", "Legendary", "Creature"], "tags": ["removal", "unheard_of"],
    }
    assert cells(card, "name", "count", "cmc", "mana_cost", "colors", "types", "tags") == [
        "Bear", "3", "2", "{W/U}{U}", "WU", "Creature Artifact", "🎯 unheard_of",
    ]


def test_a_card_without_data_still_gets_a_row():
    fields = ("name", "count", "cmc", "mana_cost", "colors", "types", "tags", "gihwr", "alsa", "value", "TIER0")
    assert cells({}, *fields) == ["Unknown", "1", "0", "", "", "", "-", "-", "-", "-", "NA"]


def test_types_keep_their_order_after_creature():
    assert cells({"types": ["Artifact", "Land"]}, "types") == ["Artifact Land"]


def test_a_table_that_does_not_count_copies_shows_no_count():
    assert cells({"count": 4}, "count", counted=False) == ["-"]


def test_the_views_own_cells_win():
    card = rated(WU={"gihwr": 58.0})
    own = {"name": "⭐ X", "value": "87"}
    assert cells(card, "name", "value", "gihwr", color="WU", own=own) == ["⭐ X", "87", "58.0"]


def test_tier_columns():
    tiers = {"TIER0": TierList(ratings={"X": Rating(rating="B+")})}
    assert cells({"name": "X"}, "TIER0", "TIER1", tier_data=tiers) == ["B+", "NA"]
    assert cells({"name": "Y"}, "TIER0", tier_data=tiers) == ["NA"]
    assert cells({"name": "X"}, "TIER0", tier_data=None) == ["NA"]


@pytest.mark.parametrize(
    "result_format, expected",
    [
        (PERCENTAGE, ["61.0", "47.0", "-", "3.2", "-1.5"]),
        (GRADE, ["A+", "F", "-", "3.2", "-1.5"]),
        (RATING, ["5.0", "0.0", "-", "3.2", "-1.5"]),
    ],
)
def test_only_win_rates_follow_the_result_format(result_format, expected):
    card = rated(WU={"gihwr": 61.0, "ohwr": 47.0, "gpwr": 0.0, "alsa": 3.24, "iwd": -1.5})
    fields = ("gihwr", "ohwr", "gpwr", "alsa", "iwd")
    assert cells(card, *fields, color="WU", result_format=result_format) == expected


@pytest.mark.parametrize("result_format", [GRADE, RATING])
@pytest.mark.parametrize("metrics", [None, Metrics()])
def test_a_win_rate_that_cannot_be_graded_is_shown_as_it_is(result_format, metrics):
    card = rated(WU={"gihwr": 58.0})
    options = {"color": "WU", "result_format": result_format, "metrics": metrics}
    assert cells(card, "gihwr", **options) == ["58.0"]
    assert cells(card, "gihwr", percent_sign=True, **options) == ["58.0%"]


def test_percent_sign_is_only_for_win_rates():
    card = rated(All_Decks={"gihwr": 58.0, "alsa": 3.2})
    assert cells(card, "gihwr", "alsa", percent_sign=True) == ["58.0%", "3.2"]
    assert cells(card, "gihwr", percent_sign=True, result_format=GRADE) == ["B+"]


ALL_DECKS = {"gihwr": 58.0, "alsa": 3.0}


@pytest.mark.parametrize(
    "stats, fallback, expected",
    [
        ({}, None, ["-", "-"]),
        ({}, IF_ABSENT, ["58.0", "3.0"]),
        ({}, IF_UNRATED, ["58.0", "3.0"]),
        ({"WU": {"gihwr": 0.0, "alsa": 5.0}}, None, ["-", "5.0"]),
        ({"WU": {"gihwr": 0.0, "alsa": 5.0}}, IF_ABSENT, ["-", "5.0"]),
        ({"WU": {"gihwr": 0.0, "alsa": 5.0}}, IF_UNRATED, ["58.0", "3.0"]),
        ({"WU": {"gihwr": 61.0, "alsa": 5.0}}, IF_UNRATED, ["61.0", "5.0"]),
    ],
)
def test_when_a_card_falls_back_to_all_decks(stats, fallback, expected):
    card = rated(All_Decks=ALL_DECKS, **stats)
    assert cells(card, "gihwr", "alsa", color="WU", fallback=fallback) == expected


def test_an_all_decks_number_is_graded_against_all_decks():
    """58.0 is one standard deviation above All Decks (B+), but not above WU."""
    card = rated(All_Decks=ALL_DECKS, WU={"gihwr": 0.0})
    metrics = Metrics(All_Decks=(54.0, 4.0), WU=(60.0, 3.0))
    options = {"color": "WU", "fallback": IF_UNRATED, "result_format": GRADE}
    assert cells(card, "gihwr", metrics=metrics, **options) == ["B+"]


def test_custom_decks_fallback_is_graded_against_the_chosen_colors():
    card = rated(All_Decks=ALL_DECKS)
    metrics = Metrics(All_Decks=(54.0, 4.0), WU=(60.0, 3.0))
    options = {"color": "WU", "fallback": IF_ABSENT, "result_format": GRADE}
    assert cells(card, "gihwr", metrics=metrics, **options) == ["C-"]


@pytest.mark.parametrize(
    "mana_cost, tag",
    [
        ("{1}{W}", "white_card"),
        ("{U}{U}", "blue_card"),
        ("{1}{B}", "black_card"),
        ("{R}", "red_card"),
        ("{G}", "green_card"),
        ("{1}{W}{U}", "gold_card"),
        ("{2}", "colorless_card"),
        ("", "colorless_card"),
        (None, "colorless_card"),
    ],
)
def test_row_color_follows_the_mana_cost(mana_cost, tag):
    rows = CardRows(settings(card_colors_enabled=True), None)
    assert rows.row({"mana_cost": mana_cost}, [], 0).tag == tag


def test_rows_are_striped_when_card_colors_are_off():
    rows = CardRows(settings(), None)
    assert [rows.row({"mana_cost": "{W}"}, [], i).tag for i in range(3)] == ["bw_odd", "bw_even", "bw_odd"]


@pytest.fixture(name="otj", scope="module")
def fixture_otj():
    dataset = Dataset()
    dataset.open_file(OTJ_PREMIER_SNAPSHOT)
    return dataset, SetMetrics(dataset)


@pytest.mark.parametrize(
    "color, expected",
    [("All Decks", ["A-", "A-", "B+"]), ("WG", ["A-", "B+", "B+"])],
)
def test_grades_on_real_data(otj, color, expected):
    dataset, metrics = otj
    card = dataset.get_data_by_name(["Colossal Rattlewurm"])[0]
    options = {"color": color, "metrics": metrics, "result_format": GRADE}
    assert cells(card, "gihwr", "ohwr", "gpwr", **options) == expected


def test_the_module_needs_no_tk():
    code = "import sys, src.card_rows; sys.exit('tkinter' in sys.modules)"
    assert subprocess.run([sys.executable, "-c", code], cwd=constants.BASE_DIR).returncode == 0
