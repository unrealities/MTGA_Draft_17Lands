import pytest
import json
from src import constants
from src.configuration import Configuration
from unittest.mock import MagicMock, patch
from src.card_logic import export_draft_to_csv, export_draft_to_json


def test_export_draft_to_csv():
    history = [
        {"Pack": 1, "Pick": 1, "Cards": ["123", "789"]},
    ]

    # Mock Picked Cards (List of lists)
    # Pack 1, Pick 1 was "123"
    picked_cards = [["123"]]

    # Mock Dataset
    mock_dataset = MagicMock()
    # History has ["123", "789"].
    # Call 1: "123" -> returns Card A
    # Call 2: "789" -> returns Card B
    mock_dataset.get_data_by_id.side_effect = [
        [{constants.DATA_FIELD_NAME: "Card A", constants.DATA_FIELD_CMC: 2}],
        [{constants.DATA_FIELD_NAME: "Card B", constants.DATA_FIELD_CMC: 3}],
    ]

    csv_output = export_draft_to_csv(history, mock_dataset, picked_cards)

    lines = csv_output.strip().split("\n")
    header = lines[0].split(",")

    assert "Picked" in header
    assert len(lines) == 3  # Header + 2 rows

    # Identify row order (iteration order)
    # Since we iterated Cards ["123", "789"], Row 1 is Card A, Row 2 is Card B

    # Row 1 (Card A, ID 123) should be picked (1)
    # CSV format: Pack, Pick, Picked, Name, ...
    row1 = lines[1].split(",")
    assert "Card A" in lines[1]
    assert row1[2] == "1"  # Picked column is index 2

    # Row 2 (Card B, ID 789) should not be picked (0)
    row2 = lines[2].split(",")
    assert "Card B" in lines[2]
    assert row2[2] == "0"


def test_export_draft_to_json():
    history = [{"Pack": 1, "Pick": 1, "Cards": ["123"]}]
    picked_cards = [["123"]]

    mock_dataset = MagicMock()
    mock_dataset.get_data_by_id.return_value = [
        {constants.DATA_FIELD_NAME: "Card A", constants.DATA_FIELD_CMC: 2}
    ]

    json_output = export_draft_to_json(history, mock_dataset, picked_cards)
    data = json.loads(json_output)

    assert data[0]["Cards"][0]["Picked"] == True


def test_export_draft_to_csv_edge_cases():
    """Verify export handles missing picks, unicode names, and empty stats."""
    history = [{"Pack": 1, "Pick": 1, "Cards": ["999"]}]
    # Picked cards map is empty (user disconnect? parsing error?)
    picked_cards = []

    mock_dataset = MagicMock()
    # Mock a card with unicode and missing stats
    mock_dataset.get_data_by_id.return_value = [
        {
            constants.DATA_FIELD_NAME: "Æther Potion",
            # Missing CMC, Colors, etc.
            constants.DATA_FIELD_DECK_COLORS: {},  # Empty stats
        }
    ]

    csv_output = export_draft_to_csv(history, mock_dataset, picked_cards)

    lines = csv_output.strip().split("\n")
    assert len(lines) == 2
    row = lines[1].split(",")

    # 1. Picked should be 0 (False) safely
    # CSV Structure: Pack, Pick, Picked, Name, Colors, CMC, Type, GIHWR, ALSA, ATA, IWD
    assert row[2] == "0"

    # 2. Name should be preserved (CSV module handles quotes/encoding)
    assert "Æther Potion" in lines[1]

    # 3. Stats should be empty strings/zeros, not crash
    # IWD is the last column (Index 10)
    assert row[10].strip() == ""


def test_get_functional_cmc_mechanics():
    """Verify the functional CMC parser handles Disguise, Spree, Cost Reduction, and missing data safely."""
    from src.card_logic import get_functional_cmc

    # 1. Disguise / Morph (Should be max 3)
    assert get_functional_cmc({"cmc": 5, "oracle_text": "disguise {2}{G}"}) == 3
    assert get_functional_cmc({"cmc": 4, "oracle_text": "face down as a 2/2"}) == 3

    # 2. General Cost Reduction
    assert (
        get_functional_cmc(
            {"cmc": 8, "oracle_text": "this spell costs {1} and {U} less"}
        )
        == 6
    )
    assert get_functional_cmc({"cmc": 5, "oracle_text": "costs 2 less to cast"}) == 3

    # 3. New Mechanics (Spree, Blitz, Cleave)
    assert (
        get_functional_cmc({"cmc": 6, "oracle_text": "spree"}) == 4
    )  # Reduced by 2 as a baseline for alt-casting
    assert get_functional_cmc({"cmc": 5, "oracle_text": "blitz {1}{R}"}) == 3

    # 4. Empty/Missing Data
    assert get_functional_cmc({}) == 0
    assert get_functional_cmc({"cmc": 2, "oracle_text": None}) == 2


class _FakeMetrics:
    def __init__(self, count):
        self.count = count

    def get_metrics(self, color, field):
        return (55.0, 3.0)

    def get_sample_count(self, color, field):
        return self.count


def _six_card_pool():
    return [{"name": f"Card {i}", "colors": ["W", "U"]} for i in range(6)]


@pytest.mark.parametrize(
    "count, expected",
    [
        (constants.AUTO_FILTER_MIN_CARDS - 1, constants.FILTER_OPTION_ALL_DECKS),
        (constants.AUTO_FILTER_MIN_CARDS, "WU"),
    ],
)
def test_auto_filter_requires_per_card_coverage(count, expected):
    """A pair mean alone is not enough: sparse datasets (FRA Quick Draft had
    WU values for 11 of 1266 cards) must keep Auto on All Decks or every card
    renders as '-'."""
    from src import card_logic

    with patch.object(card_logic, "identify_top_pairs", return_value=[["W", "U"]]):
        colors = card_logic.filter_options(
            _six_card_pool(),
            constants.FILTER_OPTION_AUTO,
            _FakeMetrics(count),
            Configuration(),
        )
    assert colors == [expected]


def test_auto_filter_waits_for_five_picks():
    from src import card_logic

    colors = card_logic.filter_options(
        _six_card_pool()[:4],
        constants.FILTER_OPTION_AUTO,
        _FakeMetrics(1000),
        Configuration(),
    )
    assert colors == [constants.FILTER_OPTION_ALL_DECKS]
