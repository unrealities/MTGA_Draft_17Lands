import json

import pytest

from src.advisor.builds import score_build
from src.advisor.deck_scorer import PAIR_FIT_WEIGHT, deck_features
from src.advisor.deck_value import marginal_values
from src.card_utils import add_pair_fits, overall_win_rate, pair_fit
from src.constants import DATA_FIELD_PAIR_FIT
from src.dataset import Dataset
from src.set_metrics import SetMetrics


def card(name, colors="UB", gihwr=55.0, types=("Creature",), samples=1000, **pairs):
    return {
        "name": name, "types": list(types), "colors": list(colors), "mana_cost": "".join(f"{{{c}}}" for c in colors) or "{2}", "cmc": 2,
        "deck_colors": {"All Decks": {"gihwr": gihwr, "samples": 9000, "ata": 4.5},
                        **{k: {"gihwr": v, "samples": samples} for k, v in pairs.items()}},
    }


def fits(*cards, pair="UB"):
    add_pair_fits({str(i): c for i, c in enumerate(cards)})
    return {c["name"]: pair_fit(c, pair) for c in cards}


def test_fit_is_the_edge_in_the_pair_over_the_pairs_average():
    # The pair adds 3 points on average: 5 for one card, 1 for the other. Half counts at 1,000 games.
    assert fits(card("Better", UB=60.0), card("Worse", UB=56.0)) == {"Better": 1.0, "Worse": -1.0}


def test_a_strong_pair_lifts_no_card():
    got = fits(card("A", UB=61.0), card("B", gihwr=50.0, UB=56.0))
    assert got == {"A": 0.0, "B": 0.0}


def test_the_average_counts_games_and_few_games_count_less():
    common, rare = card("Common", UB=55.0, samples=9000), card("Rare", UB=65.0, samples=1000)
    got = fits(common, rare)
    assert got["Common"] == pytest.approx(0.9 * -1.0)
    assert got["Rare"] == pytest.approx(0.5 * 9.0)


def test_who_gets_no_fit():
    land = card("Gate", types=("Land",), UB=70.0)
    unrated = card("New", gihwr=0.0, UB=60.0)
    got = fits(card("A", UB=60.0), card("B", UB=56.0), land, unrated, card("Elsewhere", WR=60.0), {"name": "No Stats"})
    assert got == {"A": 1.0, "B": -1.0, "Gate": 0.0, "New": 0.0, "Elsewhere": 0.0, "No Stats": 0.0}


def test_printings_share_one_sample_but_each_gets_a_fit():
    first, second = card("A", UB=60.0), card("A", UB=60.0)
    other = card("B", UB=56.0)
    fits(first, second, other)
    assert [pair_fit(c, "UB") for c in (first, second, other)] == [1.0, 1.0, -1.0]


def test_printings_cannot_push_a_pair_over_the_sample_threshold():
    assert fits(card("A", UB=60.0, samples=99), card("A", UB=60.0, samples=99),
                card("B", UB=50.0, samples=100)) == {"A": 0.0, "B": 0.0}


def test_a_pair_with_too_few_games_has_no_fits():
    assert set(fits(card("A", UB=60.0, samples=99), card("B", UB=50.0, samples=100)).values()) == {0.0}


def test_the_older_count_field_works_and_rerunning_changes_nothing():
    a, b = card("A", UB=60.0), card("B", UB=56.0)
    a["deck_colors"]["UB"]["gih"] = a["deck_colors"]["UB"].pop("samples")
    assert fits(a, b) == fits(a, b) == {"A": 1.0, "B": -1.0}


@pytest.fixture
def dataset(tmp_path):
    cards = [card("Fits", UB=61.0), card("Doesn't", UB=51.0), card("High", gihwr=60.0, UB=60.0), card("Low", gihwr=50.0, UB=50.0),
             *(card(f"Common {i}", UB=55.5) for i in range(23))]
    path = tmp_path / "TST_PremierDraft_All_Data.json"
    # Older files may write the pair as "BU".
    for c in cards:
        c["deck_colors"]["BU"] = c["deck_colors"].pop("UB")
    path.write_text(json.dumps({"meta": {"version": 3}, "card_ratings": {str(i): c for i, c in enumerate(cards)}}))
    data = Dataset()
    data.open_file(str(path))
    return data


def test_the_deck_score_counts_fit_to_the_decks_own_pair(dataset):
    metrics = SetMetrics(dataset)
    (c,) = dataset.get_data_by_name(["Fits"])
    mean, std = metrics.get_metrics("All Decks", "gihwr_estimate")
    quality = lambda colors: deck_features([{**c, "count": 23}], colors, 42, metrics)["card_quality"]  # noqa: E731
    fit = c["deck_colors"]["UB"][DATA_FIELD_PAIR_FIT]
    assert fit > 2
    assert quality(["B", "U"]) == pytest.approx((55.0 + PAIR_FIT_WEIGHT * fit - mean) / std)
    # Another pair, or one color: the overall rate alone.
    assert quality(["W", "R"]) == quality(["U"]) == pytest.approx((55.0 - mean) / std)
    assert overall_win_rate(c) == c["deck_colors"]["All Decks"]["gihwr"] == 55.0


def test_a_splash_with_more_pips_than_a_main_color_keeps_the_main_pair(dataset):
    metrics = SetMetrics(dataset)
    (blue,) = dataset.get_data_by_name(["Fits"])
    deck = [dict(blue, colors=["U"], mana_cost="{U}", count=18),
            dict(card("Black", "B"), count=3), dict(card("Red", "R"), count=2)]

    def score():
        return score_build(deck, ["U", "B", "R"], 42, metrics, splash=["R"])[0]

    before = score()
    deck[-1]["mana_cost"] = "{R}{R}"
    assert score() == pytest.approx(before)


def test_value_to_the_deck_prefers_the_card_that_fits(dataset):
    pool = dataset.get_data_by_name([f"Common {i}" for i in range(10)])
    pack = dataset.get_data_by_name(["Fits", "Doesn't"])
    values = marginal_values(pack, pool, SetMetrics(dataset))
    assert values["Fits"] > max(0.0, values["Doesn't"])
