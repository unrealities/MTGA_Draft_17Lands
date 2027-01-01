import json

import pytest

from src.advisor.deck_scorer import get_card_rating
from src.advisor.engine import DraftAdvisor
from src.card_logic import CardResult
from src.card_utils import (
    add_pair_fits,
    add_win_rate_corrections,
    add_win_rate_estimates,
    overall_win_rate,
    pair_fit,
    pair_win_rate,
)
from src.configuration import Configuration
from src.constants import DATA_FIELD_GIHWR_CORRECTION as CORRECTION
from src.constants import DATA_FIELD_GIHWR_ESTIMATE as ESTIMATE
from src.dataset import Dataset
from src.set_metrics import SetMetrics


def card(name, colors, rarity="common", gihwr=55.0, samples=5000, types=("Creature",), **pairs):
    return {
        "name": name, "types": list(types), "colors": list(colors), "rarity": rarity, "mana_cost": "{2}", "cmc": 2,
        "deck_colors": {"All Decks": {"gihwr": gihwr, "samples": samples, "ata": 4.5},
                        **{k: {"gihwr": v, "samples": 1000} for k, v in pairs.items()}},
    }


def corrected(*cards):
    ratings = {str(i): c for i, c in enumerate(cards)}
    add_win_rate_corrections(ratings)
    return {c["name"]: overall_win_rate(c) for c in cards}


def test_spells_move_by_color_and_rarity():
    rates = corrected(card("Blue", "U"), card("Red", "R"), card("Gold", "UR"), card("Artifact", ""),
                      card("Uncommon", "U", "uncommon"), card("Rare", "U", "rare"), card("Mythic", "U", "mythic"))
    over = {name: round(rate - rates["Artifact"], 2) for name, rate in rates.items()}
    assert over == {"Blue": 0.08, "Red": 0.59, "Gold": 0.45, "Artifact": 0.0,
                    "Uncommon": 0.26, "Rare": 1.01, "Mythic": 1.01}


def test_printings_share_one_sample_and_all_receive_the_correction():
    red = card("Red", "R")
    blue = card("Blue", "U")
    expected = corrected(red, blue)
    extra = card("Red", "R")
    assert corrected(red, blue, extra) == expected
    assert overall_win_rate(red) == overall_win_rate(extra) == expected["Red"]


def test_the_average_spell_by_games_in_hand_stays_put():
    cards = [card("Red", "R", samples=9000), card("Rare", "W", "rare", samples=1000)]
    rates = corrected(*cards)
    assert 0.9 * rates["Red"] + 0.1 * rates["Rare"] == pytest.approx(55.0, abs=0.01)
    assert cards[0]["deck_colors"]["All Decks"]["gihwr"] == 55.0  # 17Lands' own number


def test_lands_and_unrated_cards_are_left_alone():
    land = card("Gate", "UR", "rare", types=("Land",))
    unrated = card("New Rare", "R", "rare", gihwr=0.0, samples=90)
    ratings = {str(i): c for i, c in enumerate([land, unrated, card("A", "R", gihwr=60.0), card("B", "U", gihwr=50.0)])}
    add_win_rate_estimates(ratings)
    add_win_rate_corrections(ratings)
    assert overall_win_rate(land) == 55.0
    assert overall_win_rate(unrated) == unrated["deck_colors"]["All Decks"][ESTIMATE] == 55.0
    assert CORRECTION not in unrated["deck_colors"]["All Decks"]


def test_data_without_counts_or_statistics_is_left_alone():
    bare = card("Bare", "R")
    del bare["deck_colors"]["All Decks"]["samples"]
    ratings = {"1": bare, "2": {"name": "No Stats"}}
    add_win_rate_corrections(ratings)
    assert overall_win_rate(bare) == 55.0 and ratings["2"] == {"name": "No Stats"}


def test_the_older_count_field_works():
    old = card("Old", "R")
    old["deck_colors"]["All Decks"]["gih"] = old["deck_colors"]["All Decks"].pop("samples")
    assert corrected(old, card("Blue", "U"))["Old"] > 55.0


def test_correcting_twice_is_correcting_once():
    cards = {"1": card("Red", "R"), "2": card("Blue", "U")}
    add_win_rate_corrections(cards)
    once = json.dumps(cards)
    add_win_rate_corrections(cards)
    assert json.dumps(cards) == once


def test_a_pair_rate_moves_as_far_as_the_overall_rate():
    red, blue = card("Red", "R", UR=61.0), card("Blue", "U", UR=61.0)
    before = pair_win_rate(red, "UR")
    move = corrected(red, blue)["Red"] - 55.0
    assert move > 0 and pair_win_rate(red, "UR") == pytest.approx(before + move)
    assert pair_win_rate(red, "WB") == 0.0


@pytest.fixture
def dataset(tmp_path):
    cards = [card("Red", "R"), card("Blue", "U"), card("Rare", "R", "rare"), *(card(f"C{i}", "", gihwr=50.0 + i) for i in range(10))]
    path = tmp_path / "TST_PremierDraft_All_Data.json"
    path.write_text(json.dumps({"meta": {"version": 3}, "card_ratings": {str(i): c for i, c in enumerate(cards)}}))
    data = Dataset()
    data.open_file(str(path))
    return data


def test_advice_uses_the_correction_and_tables_do_not(dataset):
    metrics = SetMetrics(dataset)
    pack = dataset.get_data_by_name(["Blue", "Red", "Rare"])
    assert [r.card_name for r in DraftAdvisor(metrics, []).evaluate_pack(pack, 1)] == ["Rare", "Red", "Blue"]
    blue, red, _ = pack
    assert get_card_rating(red, ["All Decks"], metrics) > get_card_rating(blue, ["All Decks"], metrics)
    out = CardResult(metrics, None, Configuration(), 1).return_results(pack, ["All Decks"], ["name", "gihwr"])
    assert sorted(r["results"][1] for r in out) == [55.0, 55.0, 55.0]


def test_fit_to_the_pair_does_not_move():
    plain, moved = ({str(i): card(n, c, r, UR=g) for i, (n, c, r, g) in enumerate(
        [("Red", "R", "rare", 61.0), ("Blue", "U", "common", 52.0), ("Gold", "UR", "uncommon", 57.0)])} for _ in range(2))
    add_win_rate_corrections(moved)
    for ratings in (plain, moved):
        add_pair_fits(ratings)
    assert [pair_fit(c, "UR") for c in moved.values()] == [pair_fit(c, "UR") for c in plain.values()]
    assert pair_fit(moved["0"], "UR") > 0


def test_the_shown_average_stays_17lands_own(dataset):
    metrics, cards = SetMetrics(dataset), dataset.get_card_ratings().values()
    mean = lambda rate: round(sum(map(rate, cards)) / len(cards), 2)  # noqa: E731
    assert metrics.get_metrics("All Decks", "gihwr")[0] == mean(lambda c: c["deck_colors"]["All Decks"]["gihwr"])
    assert metrics.get_metrics("All Decks", ESTIMATE)[0] == mean(overall_win_rate)
