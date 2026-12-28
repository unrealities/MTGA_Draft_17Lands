import pytest
from unittest.mock import MagicMock, patch
from server.extract import (
    extract_17lands_data,
    extract_color_ratings,
    extract_basic_lands,
)
from server import config


@pytest.fixture
def mock_client():
    return MagicMock()


def test_extract_17lands_data(mock_client):
    """Verifies that raw 17Lands data is parsed into strict percentage floats and captures image URLs."""

    mock_response = MagicMock()
    # /api/card_data wraps the card list in a {copyright, notes, data} envelope
    mock_response.json.return_value = {
        "copyright": "(c) 2026 17Lands LLC",
        "notes": "usage notes",
        "data": [
            {
                "name": "Lightning Bolt",
                "mtga_id": 12345,
                "ever_drawn_win_rate": 0.6254,
                "opening_hand_win_rate": 0.591,
                "win_rate": 0.58,
                "drawn_improvement_win_rate": 0.045,
                "avg_seen": 2.1,
                "avg_pick": 2.0,
                "ever_drawn_game_count": 5000,
                "url": "/static/images/cards/bolt.jpg",
            }
        ],
    }
    mock_client.respectful_get.return_value = mock_response

    # Act
    data = extract_17lands_data(
        client=mock_client,
        set_code="M10",
        draft_format="PremierDraft",
        valid_archetypes=["All Decks", "UR"],
        user_group="All",
        time_period="ALL_TIME",
    )

    # Assert
    assert "All Decks" in data
    assert "Lightning Bolt" in data["All Decks"]

    card_stats = data["All Decks"]["Lightning Bolt"]
    assert card_stats["arena_id"] == 12345
    assert card_stats["gihwr"] == 62.54  # 0.6254 * 100
    assert card_stats["ohwr"] == 59.1  # 0.591 * 100
    assert card_stats["iwd"] == 4.5  # 0.045 * 100
    assert card_stats["samples"] == 5000
    assert "17lands_images" in card_stats
    assert (
        card_stats["17lands_images"][0]
        == "https://www.17lands.com/static/images/cards/bolt.jpg"
    )


def test_extract_17lands_data_uses_api_card_data_endpoint(mock_client):
    """Regression: card ratings must hit www.17lands.com/api/card_data with the
    event_type param. The old /card_ratings/data route still answers 200 but
    ignores colors/time_period, collapsing every archetype into an identical
    stale snapshot, and api.17lands.com no longer answers at all (404 since 2026-11-07)."""

    mock_response = MagicMock()
    mock_response.json.return_value = {"data": [{"name": "Some Card", "mtga_id": 1}]}
    mock_client.respectful_get.return_value = mock_response

    extract_17lands_data(
        client=mock_client,
        set_code="MSH",
        draft_format="PremierDraft",
        valid_archetypes=["All Decks", "WU"],
        user_group="All",
        time_period="ALL_TIME",
    )

    calls = mock_client.respectful_get.call_args_list
    assert calls, "expected at least one card data request"

    for call in calls:
        url = call.args[0] if call.args else call.kwargs["url"]
        assert url == "https://www.17lands.com/api/card_data"

    # The "All Decks" request must not carry a colors filter; the "WU"
    # request must, so the per-archetype data is actually distinct.
    all_decks_params = calls[0].kwargs["params"]
    wu_params = calls[1].kwargs["params"]
    assert "colors" not in all_decks_params
    assert wu_params["colors"] == "WU"
    # The endpoint renamed format -> event_type; sending the old param would be
    # silently ignored.
    assert all_decks_params["event_type"] == "PremierDraft"
    assert "format" not in all_decks_params
    # ALL_TIME preset must be sent so the endpoint returns full history rather
    # than defaulting to its LAST_DAY drop-down value. Legacy date params are gone.
    assert all_decks_params["time_period"] == "ALL_TIME"
    assert wu_params["time_period"] == "ALL_TIME"
    assert "start_date" not in wu_params
    assert "end_date" not in wu_params


def test_extract_color_ratings(mock_client):
    """Verifies that color ratings normalize color strings and filter out low sample sizes."""

    # Temporarily lower threshold for easy testing
    config.MIN_GAMES_THRESHOLD = 500

    mock_response = MagicMock()
    mock_response.json.return_value = [
        {"is_summary": True, "color_name": "All Decks", "games": 50000},
        {"short_name": "GW", "games": 1000, "wins": 550},  # Valid, but backwards name
        {"short_name": "UR", "games": 100, "wins": 50},  # Below threshold (100 < 500)
    ]
    mock_client.respectful_get.return_value = mock_response

    ratings, games_played, total_games = extract_color_ratings(
        mock_client, "M10", "PremierDraft", "All", "ALL_TIME"
    )

    # Assertions
    assert total_games == 50000
    assert "WG" in ratings  # Normalized from GW -> WG
    assert ratings["WG"] == 55.0  # (550/1000) * 100
    assert "UR" not in ratings  # Excluded due to low game count


@patch("server.extract.os.path.exists", return_value=False)
@patch("server.extract.open")
def test_extract_basic_lands_api_call(mock_open, mock_exists, mock_client):
    """Verifies Scryfall fallback for MTG Arena Basic Lands."""
    mock_response = MagicMock()
    mock_response.status_code = 200
    mock_response.json.return_value = {
        "data": [
            {
                "name": "Island",
                "arena_id": 999,
                "type_line": "Basic Land — Island",
                "colors": [],
                "mana_cost": "",
            },
            {"name": "Random Card", "arena_id": 123},  # Should be ignored
        ],
        "next_page": None,
    }
    mock_client.respectful_get.return_value = mock_response

    lands = extract_basic_lands(mock_client)

    assert "Island" in lands
    assert lands["Island"]["arena_ids"] == [999]
    assert "Random Card" not in lands


def test_extract_scryfall_data_dfc_mapping(mock_client):
    """Verifies that DFCs map both their full name and front name to the card data."""
    from server.extract import extract_scryfall_data

    mock_response = MagicMock()
    mock_response.status_code = 200
    mock_response.json.return_value = {
        "data": [
            {
                "name": "Okiba Reckoner Raid // Nezumi Road Captain",
                "arena_id": 79544,
                "cmc": 1.0,
                "type_line": "Enchantment — Saga // Enchantment Creature — Rat Rogue",
                "mana_cost": "{B}",
            }
        ],
        "next_page": None,
    }
    mock_client.respectful_get.return_value = mock_response

    # Act
    cards = extract_scryfall_data(mock_client, "NEO")

    # Assert
    assert "Okiba Reckoner Raid // Nezumi Road Captain" in cards
    assert "Okiba Reckoner Raid" in cards

    # Both keys should point to the exact same mapped data
    assert cards["Okiba Reckoner Raid"]["arena_ids"] == [79544]
    assert cards["Okiba Reckoner Raid"]["cmc"] == 1
    assert "Creature" in cards["Okiba Reckoner Raid"]["types"]


def test_extract_scryfall_adventure_and_supertypes(mock_client):
    """Verifies that Adventures alias both faces and preserve Super Types."""
    from server.extract import extract_scryfall_data

    mock_response = MagicMock()
    mock_response.status_code = 200
    mock_response.json.return_value = {
        "data": [
            {
                "name": "Brazen Borrower // Petty Theft",
                "arena_id": 70186,
                "cmc": 3.0,
                "type_line": "Legendary Creature — Faerie Rogue // Instant — Adventure",
                "mana_cost": "{1}{U}{U}",
            }
        ],
        "next_page": None,
    }
    mock_client.respectful_get.return_value = mock_response

    # Act
    cards = extract_scryfall_data(mock_client, "ELD")

    # Assert aliasing
    assert "Brazen Borrower // Petty Theft" in cards
    assert "Brazen Borrower" in cards
    assert "Petty Theft" in cards  # The Adventure half is perfectly searchable

    # Assert Super Types are preserved
    primary_card = cards["Brazen Borrower"]
    assert "Creature" in primary_card["types"]
    assert "Instant" in primary_card["types"]
    assert "Adventure" in primary_card["subtypes"]


def test_extract_scryfall_by_names(mock_client):
    """Verify bulk fetching bonus sheet cards resolves correctly."""
    from server.extract import extract_scryfall_by_names

    mock_response = MagicMock()
    mock_response.status_code = 200
    mock_response.json.return_value = {
        "data": [
            {
                "name": "Crackle with Power",
                "arena_id": 888,
                "cmc": 3,
                "type_line": "Sorcery",
                "mana_cost": "{X}{X}{X}{R}",
                "colors": ["R"],
            }
        ],
        "next_page": None,
    }
    mock_client.respectful_get.return_value = mock_response

    names = ["Crackle with Power", "Missing Card"]
    cards = extract_scryfall_by_names(mock_client, names)

    assert "Crackle with Power" in cards

    c = cards["Crackle with Power"]
    assert c["arena_ids"] == [888]
    assert c["cmc"] == 3
    assert "Sorcery" in c["types"]
    assert "R" in c["colors"]


def test_get_historical_start_dates_success(mock_client):
    """Verify we can fetch the 17Lands filter file to determine when a set truly started logging data."""
    from server.extract import get_historical_start_dates

    mock_response = MagicMock()
    mock_response.json.return_value = {
        "start_dates": {"M10": "2019-01-01T00:00:00Z", "OTJ": "2024-04-16T15:00:00Z"}
    }
    mock_client.respectful_get.return_value = mock_response

    dates = get_historical_start_dates(mock_client)

    assert "M10" in dates
    assert dates["OTJ"] == "2024-04-16T15:00:00Z"


def test_get_historical_start_dates_failure(mock_client):
    """Verify network crashes safely return an empty dictionary to prevent pipeline halting."""
    from server.extract import get_historical_start_dates

    mock_client.respectful_get.side_effect = Exception("HTTP 500 Server Error")

    dates = get_historical_start_dates(mock_client)
    assert dates == {}  # Safe fallback


def _by_period(recent):
    """A client serving all-time ratings, and `recent` for LAST_WEEK."""
    def get(url, params):
        if params["time_period"] == "LAST_WEEK" and isinstance(recent, Exception):
            raise recent
        rows = recent if params["time_period"] == "LAST_WEEK" else [
            {"name": n, "mtga_id": i, "ever_drawn_win_rate": 0.6, "avg_seen": 5.0, "avg_pick": 4.0}
            for i, n in enumerate(("Up /// Down", "Rare"), 1)
        ]
        return MagicMock(json=MagicMock(return_value={"data": rows}))

    return MagicMock(respectful_get=MagicMock(side_effect=get))


def _extract(client, time_period="ALL_TIME", user_group="Top"):
    return extract_17lands_data(client, "MSH", "PremierDraft", ["All Decks", "WU"], user_group, time_period)


def test_average_picks_come_from_the_last_week():
    client = _by_period([
        {"name": "Up /// Down", "ever_drawn_win_rate": 0.5, "avg_seen": 3.0, "avg_pick": 2.346},
        {"name": "Rare", "avg_pick": None},  # 17Lands shows none under 200 picks
        {"name": "New to the week", "avg_pick": 1.0},
    ])
    data = _extract(client)
    assert client.respectful_get.call_args.kwargs["params"] == {
        "expansion": "MSH", "event_type": "PremierDraft", "time_period": "LAST_WEEK", "user_group": "top",
    }
    assert {n: s["ata"] for n, s in data["All Decks"].items()} == {"Up // Down": 2.35, "Rare": 4.0}
    # Nothing else changes.
    assert data["All Decks"]["Up // Down"]["gihwr"] == 60.0 and data["All Decks"]["Up // Down"]["alsa"] == 5.0
    assert data["WU"]["Up // Down"]["ata"] == 4.0


def test_all_time_average_picks_stay_if_the_last_week_fails_or_is_not_wanted():
    assert _extract(_by_period(RuntimeError("down")))["All Decks"]["Rare"]["ata"] == 4.0
    client = _by_period([{"name": "Rare", "avg_pick": 1.0}])
    assert _extract(client, "LATEST_EVENT")["All Decks"]["Rare"]["ata"] == 4.0
    assert client.respectful_get.call_count == 2


INVALID_PICKS = ["NaN", float("nan"), "Infinity", True, False, -4, 0, 0.001, "", "early", [3], {}, None]


@pytest.mark.parametrize("invalid", INVALID_PICKS)
def test_an_invalid_weekly_pick_keeps_the_all_time_one(invalid):
    """The other cards still get theirs, and the app accepts the dataset."""
    from server.transform import transform_payload
    from src.dataset_updater import validate_dataset_payload

    data = _extract(_by_period([
        {"name": "Up /// Down", "avg_pick": 2.346},
        {"name": "Rare", "avg_pick": invalid},
    ]))
    assert {n: s["ata"] for n, s in data["All Decks"].items()} == {"Up // Down": 2.35, "Rare": 4.0}
    # The app wants at least ten cards
    for i in range(3, 12):
        data["All Decks"][f"Card {i}"] = {**data["All Decks"]["Rare"], "arena_id": i}
    dataset = transform_payload("MSH", "PremierDraft", {}, data, {}, {}, "2026-11-01", "2026-12-01", 100)
    validate_dataset_payload(dataset)
    assert dataset["card_ratings"]["1"]["deck_colors"]["All Decks"]["ata"] == 2.35
    assert dataset["card_ratings"]["2"]["deck_colors"]["All Decks"]["ata"] == 4.0
