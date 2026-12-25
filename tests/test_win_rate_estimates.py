import json
from pathlib import Path

import pytest

from src.advisor.deck_scorer import get_card_rating
from src.advisor.engine import DraftAdvisor
from src.card_logic import CardResult
from src.card_utils import add_win_rate_estimates, overall_win_rate, pair_win_rate
from src.configuration import Configuration
from src.constants import DATA_FIELD_GIHWR_ESTIMATE as ESTIMATE
from src.dataset import Dataset
from src.set_metrics import SetMetrics


def card(name, gihwr, ata, types=("Creature",)):
    return {
        "name": name, "types": list(types), "colors": ["W"], "mana_cost": "{1}{W}", "cmc": 2,
        "deck_colors": {"All Decks": {"gihwr": gihwr, "ata": ata, "samples": 600 if gihwr else 90}},
    }


def ratings():
    # Mean 55, SD 5.
    cards = [card("Good", 60.0, 2.0), card("Bad", 50.0, 9.0), card("New Rare", 0.0, 2.5),
             card("New Filler", 0.0, 12.5), card("Unseen", 0.0, 0.0),
             card("Plains", 0.0, 13.0, ("Basic", "Land"))]
    return {str(i): c for i, c in enumerate(cards)}


def by_name(cards):
    return {c["name"]: c for c in cards.values()}


def test_only_unrated_cards_someone_picked_get_an_estimate():
    cards = ratings()
    add_win_rate_estimates(cards)
    rates = {name: overall_win_rate(c) for name, c in by_name(cards).items()}
    # Half an SD above the mean at pick 2.5, two below it at pick 12.5.
    assert rates == {"Good": 60.0, "Bad": 50.0, "New Rare": 57.5, "New Filler": 45.0,
                     "Unseen": 0.0, "Plains": 0.0}
    # 17Lands' own field is untouched, and rated cards carry no estimate.
    assert by_name(cards)["New Rare"]["deck_colors"]["All Decks"]["gihwr"] == 0.0
    assert ESTIMATE not in by_name(cards)["Good"]["deck_colors"]["All Decks"]


@pytest.mark.parametrize("rated", [0, 1])
def test_no_estimate_without_two_rated_cards(rated):
    cards = {"1": card("A", 60.0 if rated else 0.0, 2.0), "2": card("B", 0.0, 3.0)}
    add_win_rate_estimates(cards)
    assert overall_win_rate(cards["2"]) == 0.0


def test_cards_without_statistics_are_left_alone():
    cards = {**ratings(), "9": {"name": "No Stats"}}
    add_win_rate_estimates(cards)
    assert overall_win_rate(cards["9"]) == 0.0 and cards["9"] == {"name": "No Stats"}


@pytest.fixture
def dataset(tmp_path):
    cards = ratings()
    cards.update({str(100 + i): card(f"Common {i}", 55.0, 5.0) for i in range(6)})
    path = tmp_path / "TST_PremierDraft_All_Data.json"
    path.write_text(json.dumps({"meta": {"version": 3}, "card_ratings": cards}))
    data = Dataset()
    data.open_file(str(path))
    return data


def test_the_advisor_ranks_unrated_cards_by_their_estimate(dataset):
    metrics = SetMetrics(dataset)
    names = ["New Filler", "Unseen", "New Rare", "Common 1"]
    recs = DraftAdvisor(metrics, []).evaluate_pack(dataset.get_data_by_name(names), 1)
    assert [r.card_name for r in recs][:2] == ["New Rare", "Common 1"]
    reasons = {r.card_name: r.reasoning for r in recs}
    assert DraftAdvisor.ESTIMATE_REASON in reasons["New Rare"]
    assert DraftAdvisor.ESTIMATE_REASON not in reasons["Common 1"]


def test_the_deck_builder_scores_estimates_against_all_scored_cards(dataset):
    metrics = SetMetrics(dataset)
    rare = dataset.get_data_by_name(["New Rare"])[0]
    assert get_card_rating(rare, ["W"], metrics) == overall_win_rate(rare) > 55.0
    # Eight cards have a rate and two more an estimate. The mean the app shows
    # is 17Lands' own.
    assert metrics.get_sample_count("All Decks", "gihwr") == 8
    assert metrics.get_sample_count("All Decks", ESTIMATE) == 10
    assert metrics.get_metrics("All Decks", "gihwr")[0] == 55.0


def test_tables_do_not_show_an_estimate_as_a_win_rate(dataset):
    rare = dataset.get_data_by_name(["New Rare"])
    out = CardResult(SetMetrics(dataset), None, Configuration(), 1).return_results(
        rare, ["All Decks"], ["name", "gihwr"]
    )
    assert out[0]["results"] == ["New Rare", "-"]


def in_pair(rate, games, overall=50.0):
    pair = {"gihwr": rate} if games is None else {"gihwr": rate, "samples": games}
    return {"name": "X", "deck_colors": {"All Decks": {"gihwr": overall}, "WU": pair}}


def test_a_pair_rate_counts_by_the_games_behind_it():
    assert pair_win_rate(in_pair(60.0, 1000), "WU") == 55.0
    assert pair_win_rate(in_pair(60.0, 500), "WU") == 53.33
    assert pair_win_rate(in_pair(60.0, 99000), "WU") == 59.9


def test_a_pair_rate_with_nothing_to_shrink_toward_or_no_count_stays():
    assert pair_win_rate(in_pair(60.0, 1000, overall=0.0), "WU") == 60.0
    assert pair_win_rate(in_pair(60.0, None), "WU") == 60.0
    assert pair_win_rate(in_pair(0.0, 300), "WU") == 0.0
    assert pair_win_rate(in_pair(60.0, 1000), "BR") == 0.0


@pytest.mark.parametrize("field", ["samples", "gih"])
def test_either_count_field_shrinks_a_pair_rate(dataset, field):
    """Private Eye in the bundled MKM dataset, which counts games under "gih"."""
    card = {"name": "Private Eye", "deck_colors": {
        "All Decks": {"gihwr": 58.75}, "UB": {"gihwr": 51.52, field: 528}}}
    assert pair_win_rate(card, "UB") == 56.25
    advisor = DraftAdvisor(SetMetrics(dataset), [])
    advisor.main_archetype = "UB"
    assert advisor._calculate_base_score(card) == advisor._score_from_wr(56.25)
    assert get_card_rating(card, ["U", "B"]) == pytest.approx(0.7 * 56.25 + 0.3 * 58.75)


def test_a_count_of_zero_is_a_count():
    card = in_pair(60.0, 0)
    assert pair_win_rate(card, "WU") == 50.0
    card["deck_colors"]["WU"]["gih"] = 1000
    assert pair_win_rate(card, "WU") == 50.0
    del card["deck_colors"]["WU"]["samples"]
    card["deck_colors"]["WU"]["gih"] = 0
    assert pair_win_rate(card, "WU") == 50.0


def test_a_bundled_older_dataset_shrinks_its_pair_rates():
    path = Path(__file__).parent / "data" / "MKM_PremierDraft_Data_2024_5_3.json"
    cards = json.loads(path.read_text(encoding="utf-8"))["card_ratings"].values()
    (card,) = [c for c in cards if c["name"] == "Private Eye"]
    assert pair_win_rate(card, "UB") == 56.25


def test_the_advisor_and_the_deck_builder_read_the_shrunk_rate(dataset):
    card = in_pair(60.0, 1000)
    advisor = DraftAdvisor(SetMetrics(dataset), [])
    advisor.main_archetype = "WU"
    assert advisor._calculate_base_score(card) == advisor._score_from_wr(55.0)
    advisor.main_archetype = "All Decks"
    assert advisor._calculate_base_score(card) == advisor._score_from_wr(50.0)
    assert get_card_rating(card, ["U", "W"]) == pytest.approx(0.7 * 55.0 + 0.3 * 50.0)
