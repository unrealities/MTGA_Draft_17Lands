import pytest
import json
import os
import requests
from unittest.mock import patch, mock_open, MagicMock
from src.seventeenlands import Seventeenlands
from src import constants

# --- Fixtures ---


@pytest.fixture
def mock_session():
    """Creates a mock session with a pre-configured response."""
    session = MagicMock()
    response = MagicMock()
    # Default to raising HTTPError for bad status codes
    response.raise_for_status = MagicMock()
    session.get.return_value = response
    return session, response


@pytest.fixture
def seventeenlands(mock_session, monkeypatch, tmp_path):
    """Fixture to create a Seventeenlands instance with a mocked session."""
    session, _ = mock_session
    monkeypatch.setattr(Seventeenlands, "CACHE_DIR", str(tmp_path))
    sl = Seventeenlands()
    sl.session = session
    return sl


# --- Test Cases ---


def test_process_card_ratings(seventeenlands):
    """
    Tests the processing of raw JSON data from the 17Lands API into the internal structure.
    """
    # Arrange: Mock 17Lands API response
    mock_api_data = [
        {
            "name": "Sol Ring",
            "url": "/static/images/cards/s_123.jpg",
            "ever_drawn_win_rate": 0.65,
            "avg_seen": 1.1,
            "drawn_improvement_win_rate": 0.1,
            "drawn_game_count": 1000,
        },
        {
            "name": "Island",
            "url": "https://c1.scryfall.com/island.jpg",
            "ever_drawn_win_rate": None,  # Test null value
            "avg_seen": 9.5,
            "drawn_improvement_win_rate": -0.05,
            "drawn_game_count": 500,
        },
    ]
    color = "All Decks"
    card_data = {}

    # Act
    seventeenlands.process_card_ratings(color, mock_api_data, card_data)

    # Assert
    assert "Sol Ring" in card_data
    assert "Island" in card_data

    sol_ring_data = card_data["Sol Ring"]
    # Verify image URL expansion logic
    assert sol_ring_data[constants.DATA_SECTION_IMAGES] == [
        "https://www.17lands.com/static/images/cards/s_123.jpg"
    ]

    # Check that ratings were appended correctly
    # Structure: [{'All Decks': {...}}]
    sol_ring_ratings = sol_ring_data[constants.DATA_SECTION_RATINGS][0][color]
    assert (
        sol_ring_ratings[constants.DATA_FIELD_GIHWR] == 65.0
    )  # Check percentage conversion
    assert sol_ring_ratings[constants.DATA_FIELD_ALSA] == 1.1
    assert (
        sol_ring_ratings[constants.DATA_FIELD_IWD] == 10.0
    )  # Check percentage conversion
    assert sol_ring_ratings[constants.DATA_FIELD_NGD] == 1000

    island_ratings = card_data["Island"][constants.DATA_SECTION_RATINGS][0][color]
    assert island_ratings[constants.DATA_FIELD_GIHWR] == 0.0  # Check null handling
    assert island_ratings[constants.DATA_FIELD_IWD] == -5.0  # Check negative percentage


def test_build_card_ratings_url(seventeenlands):
    """
    Tests the URL construction for fetching card ratings.
    """
    # Arrange
    set_code = "TLA"
    draft = "PremierDraft"
    time_period = "ALL_TIME"
    user_group = constants.LIMITED_USER_GROUP_ALL
    color = constants.FILTER_OPTION_ALL_DECKS

    # Act
    url = seventeenlands.build_card_ratings_url(
        set_code, draft, time_period, user_group, color
    )

    # Assert
    expected_url = (
        "https://www.17lands.com/api/card_data?expansion=TLA"
        "&event_type=PremierDraft&time_period=ALL_TIME"
    )
    assert url == expected_url


def test_download_card_ratings(mock_session, seventeenlands):
    """
    Tests the download_card_ratings function to ensure it fetches and processes data correctly.
    """
    session, response = mock_session
    # /api/card_data wraps the card list in a {copyright, notes, data} envelope
    response.json.return_value = {
        "copyright": "(c) 2026 17Lands LLC",
        "notes": "usage notes",
        "data": [
            {
                "name": "Test Card",
                "url": "/static/images/cards/test_card.jpg",
                "ever_drawn_win_rate": 0.6,
                "avg_seen": 2.5,
                "drawn_improvement_win_rate": 0.05,
                "drawn_game_count": 1000,
            }
        ],
    }

    set_code = "TLA"
    draft = "PremierDraft"
    time_period = "ALL_TIME"
    user_group = constants.LIMITED_USER_GROUP_ALL
    color = constants.FILTER_OPTION_ALL_DECKS
    card_data = {}

    # Act
    seventeenlands.download_card_ratings(
        set_code, color, draft, time_period, user_group, card_data
    )

    # Assert
    assert "Test Card" in card_data
    assert card_data["Test Card"][constants.DATA_SECTION_IMAGES] == [
        "https://www.17lands.com/static/images/cards/test_card.jpg"
    ]
    assert len(card_data["Test Card"][constants.DATA_SECTION_RATINGS]) == 1
    session.get.assert_called_once()

    # The old /card_ratings/data route silently ignores filters; make sure we
    # hit /api/card_data with its renamed event_type param.
    called_url = session.get.call_args[0][0]
    called_params = session.get.call_args[1]["params"]
    assert called_url == "https://www.17lands.com/api/card_data"
    assert called_params["event_type"] == "PremierDraft"
    assert "format" not in called_params


def test_download_color_ratings(mock_session, seventeenlands):
    """
    Tests the download_color_ratings function to ensure it fetches and processes color ratings correctly.
    """
    session, response = mock_session
    response.json.return_value = [
        {
            "short_name": "W",
            "is_summary": False,
            "games": 6000,
            "wins": 3000,
        },
        {
            "color_name": "All Decks",
            "is_summary": True,
            "games": 10000,
        },
    ]

    set_code = "TLA"
    draft = "PremierDraft"
    time_period = "ALL_TIME"
    user_group = constants.LIMITED_USER_GROUP_ALL

    # Act
    color_ratings, game_count = seventeenlands.download_color_ratings(
        set_code, draft, time_period, user_group
    )

    # Assert
    assert color_ratings["W"] == 50.0  # 3000 wins out of 6000 games
    assert game_count == 10000
    session.get.assert_called_once()


def test_seventeenlands_color_ratings_normalization(mock_session, seventeenlands):
    """
    Verify that download_color_ratings normalizes keys from the API response.
    If the API returns "GW" but the app expects "WG", this method should handle it.
    """
    session, response = mock_session
    # Mock API response with non-standard order ("GW" instead of "WG")
    response.json.return_value = [
        {"short_name": "GW", "is_summary": False, "games": 6000, "wins": 3000},
        {"color_name": "All Decks", "is_summary": True, "games": 10000},
    ]

    # We pass a filter that includes the *Normalized* key "WG"
    # The function should be able to map "GW" from API to "WG"
    ratings, game_count = seventeenlands.download_color_ratings(
        "SET", "Draft", "ALL_TIME", "User", color_filter=["WG"]
    )

    # Check that the key in the returned dictionary is normalized to "WG"
    assert "WG" in ratings
    assert ratings["WG"] == 50.0
    assert "GW" not in ratings  # Should not contain the raw key if it was normalized


def test_process_color_ratings_fallback_logic(seventeenlands):
    """
    Verify that _process_color_ratings handles entries missing 'short_name'
    by parsing 'color_name' (e.g. "(UB)") as a fallback.
    """
    # Mock data where 'short_name' is missing (older API style or edge case)
    mock_api_data = [
        {
            "color_name": "Dimir (UB)",
            # "short_name": "UB", <--- MISSING
            "is_summary": False,
            "games": 6000,
            "wins": 3000,
        },
        {
            "color_name": "Simic (GU)",  # Non-standard order in name
            "short_name": "",  # Empty string
            "is_summary": False,
            "games": 10000,
            "wins": 6000,
        },
    ]

    ratings, game_count = seventeenlands._process_color_ratings(mock_api_data, None)

    # "UB" extracted from "Dimir (UB)"
    assert "UB" in ratings
    assert ratings["UB"] == 50.0

    # "GU" extracted from "Simic (GU)" and normalized to "UG"
    assert "UG" in ratings
    assert ratings["UG"] == 60.0


def test_get_draft_record_success(mock_session, seventeenlands):
    """Verify that a valid 17Lands draft record is retrieved and parsed."""
    session, response = mock_session
    response.status_code = 200
    response.json.return_value = {"wins": 7, "losses": 2}

    # Act
    record = seventeenlands.get_draft_record("draft-uuid-1234")

    # Assert
    assert record is not None
    assert record["wins"] == 7
    assert record["url"] == "https://www.17lands.com/draft/draftuuid1234"

    # Verify UUID formatting (hyphens stripped)
    session.get.assert_called_once()
    called_url = session.get.call_args[0][0]
    assert "draftuuid1234" in called_url


def test_get_draft_record_not_found(mock_session, seventeenlands):
    """Verify graceful handling when 17Lands doesn't track the draft."""
    session, response = mock_session
    response.status_code = 200
    response.json.return_value = {}  # Missing 'wins' key

    record = seventeenlands.get_draft_record("draft-uuid-1234")
    assert record is None


@patch("src.seventeenlands.is_cache_stale")
def test_fetch_archetype_with_cache_hit(mock_stale, seventeenlands, tmp_path):
    """Verify that a valid cache completely bypasses the network call."""
    mock_stale.return_value = False

    # Override CACHE_DIR to our tmp_path
    seventeenlands.CACHE_DIR = str(tmp_path)
    cache_path = tmp_path / "otj_premierdraft_all_time_all_all_v2.json"
    cache_path.write_text(json.dumps([{"name": "Cached Card"}]))

    # Act
    data, from_cache = seventeenlands._fetch_archetype_with_cache(
        "OTJ", "PremierDraft", "ALL_TIME", "All", "All"
    )

    # Assert
    assert from_cache is True
    assert data[0]["name"] == "Cached Card"
    assert seventeenlands.session.get.call_count == 0  # No network hit!


@patch("src.seventeenlands.is_cache_stale")
def test_fetch_archetype_with_cache_miss_writes_to_disk(
    mock_stale, mock_session, seventeenlands, tmp_path
):
    """Verify that a cache miss hits the network and safely writes a new cache file."""
    mock_stale.return_value = True
    session, response = mock_session
    response.json.return_value = {"data": [{"name": "Network Card"}]}

    seventeenlands.CACHE_DIR = str(tmp_path)

    # Act
    data, from_cache = seventeenlands._fetch_archetype_with_cache(
        "OTJ", "PremierDraft", "ALL_TIME", "All", "All"
    )

    # Assert
    assert from_cache is False
    assert data[0]["name"] == "Network Card"
    assert session.get.call_count == 1

    # Must hit the new /api/card_data endpoint with event_type (the old
    # /card_ratings/data route ignores colors/time_period).
    called_url = session.get.call_args[0][0]
    assert "/api/card_data?" in called_url
    assert "event_type=PremierDraft" in called_url
    assert "format=" not in called_url

    # Verify the cache file was actually created by the method, storing the
    # unwrapped card list (v2 marker skips stale pre-migration cache files)
    cache_path = tmp_path / "otj_premierdraft_all_time_all_all_v2.json"
    assert cache_path.exists()
    assert json.loads(cache_path.read_text())[0]["name"] == "Network Card"


@patch("src.seventeenlands.is_cache_stale")
def test_fetch_archetype_tolerates_bare_list_payload(
    mock_stale, mock_session, seventeenlands, tmp_path
):
    """A bare JSON array (old response shape) must still parse, so any future
    un-wrapping by 17Lands doesn't break the client."""
    mock_stale.return_value = True
    session, response = mock_session
    response.json.return_value = [{"name": "Bare Card"}]

    seventeenlands.CACHE_DIR = str(tmp_path)

    data, from_cache = seventeenlands._fetch_archetype_with_cache(
        "OTJ", "PremierDraft", "ALL_TIME", "All", "All"
    )

    assert from_cache is False
    assert data[0]["name"] == "Bare Card"


@patch("src.seventeenlands.is_cache_stale")
def test_fetch_archetype_preserves_expansion_case(
    mock_stale, mock_session, seventeenlands, tmp_path
):
    """17Lands matches the `expansion` query param case-sensitively. Cube
    expansions are named 'Cube - Powered', 'Cube', 'Cube - Planar' (plus
    'Chaos', 'Ravnica', 'Remix - Artifacts'); sending 'CUBE - POWERED' answers
    200 with an empty list, which surfaces as '0 cards matched'."""
    mock_stale.return_value = True
    session, response = mock_session
    response.json.return_value = {"data": []}
    seventeenlands.CACHE_DIR = str(tmp_path)

    seventeenlands._fetch_archetype_with_cache(
        "Cube - Powered", "PremierDraft", "LATEST_EVENT", "All Decks", "All"
    )

    called_url = session.get.call_args[0][0]
    assert "expansion=Cube - Powered&" in called_url
    assert "CUBE" not in called_url


def test_download_color_ratings_http_errors(mock_session, seventeenlands):
    """Verify that download_color_ratings explicitly traps rate limit and forbidden errors."""
    session, response = mock_session

    # 429 Too Many Requests
    response.status_code = 429
    with pytest.raises(Exception, match="Rate Limited"):
        seventeenlands.download_color_ratings("TLA", "Draft", "ALL_TIME", "All")

    # 403 Forbidden (WAF Block)
    response.status_code = 403
    with pytest.raises(Exception, match="Access Denied"):
        seventeenlands.download_color_ratings("TLA", "Draft", "ALL_TIME", "All")


@pytest.mark.parametrize(
    "payload",
    [None, {}, {"error": "Unavailable"}, {"data": None}, {"data": {}},
     {"data": "invalid"}, [None], ["card"],
     [{"name": 123}], [{"name": " "}],
     [{"name": "Card", "url": []}],
     [{"name": "Card", "ever_drawn_win_rate": "bad"}],
     [{"name": "Card", "ever_drawn_win_rate": float("nan")}],
     [{"name": "Card", "avg_seen": float("inf")}],
     [{"name": "Card", "avg_pick": True}],
     [{"name": "Card", "ever_drawn_game_count": -1}],
     [{"name": "Card", "drawn_game_count": 1.5}],
     [{"name": "Good Card"}, {"name": "Bad Card", "url_back": 12}]],
)
def test_invalid_card_response_preserves_cache_and_ratings(
    payload, mock_session, seventeenlands, tmp_path
):
    """Malformed successes must neither erase ratings nor poison an old cache."""
    _, response = mock_session
    response.json.return_value = payload
    cache_path = tmp_path / "otj_premierdraft_all_time_all_all_v2.json"
    original = json.dumps([{"name": "Previous Card"}])
    cache_path.write_text(original, encoding="utf-8")
    with patch("src.seventeenlands.is_cache_stale", return_value=True):
        with pytest.raises(ValueError, match="Invalid 17Lands card data"):
            seventeenlands._fetch_archetype_with_cache(
                "OTJ", "PremierDraft", "ALL_TIME", "All"
            )
    assert cache_path.read_text(encoding="utf-8") == original
    ratings = {"Existing Card": {"ratings": []}}
    with pytest.raises(ValueError, match="Invalid 17Lands card data"):
        seventeenlands.download_card_ratings(
            "OTJ", "All Decks", "PremierDraft", "ALL_TIME", "All", ratings
        )
    assert ratings == {"Existing Card": {"ratings": []}}


@pytest.mark.parametrize(
    "cached", [b"{broken", b"\xff", b'{"error": "Unavailable"}', b'[null]',
               b'[{"name": "Card", "ever_drawn_win_rate": "bad"}]']
)
def test_unusable_cache_is_refetched(cached, mock_session, seventeenlands, tmp_path):
    session, response = mock_session
    cards = [{"name": "Fresh Card"}]
    response.json.return_value = {"data": cards}
    cache_path = tmp_path / "otj_premierdraft_all_time_all_all_v2.json"
    cache_path.write_bytes(cached)
    assert seventeenlands._fetch_archetype_with_cache(
        "OTJ", "PremierDraft", "ALL_TIME", "All"
    ) == (cards, False)
    session.get.assert_called_once()
    assert json.loads(cache_path.read_text(encoding="utf-8")) == cards


@pytest.mark.parametrize(
    "failure_point", ["is_cache_stale", "open", "tempfile.mkstemp", "os.replace"]
)
def test_cache_io_failure_does_not_discard_download(
    failure_point, mock_session, seventeenlands, tmp_path
):
    _, response = mock_session
    cards = [{"name": "Fresh Card"}]
    response.json.return_value = {"data": cards}
    cache_path = tmp_path / "otj_premierdraft_all_time_all_all_v2.json"
    # Empty caches always trigger a download, allowing read and write failures.
    cache_path.write_text("[]", encoding="utf-8")
    with patch(
        "src.seventeenlands." + failure_point,
        side_effect=OSError("Cache unavailable"),
    ):
        assert seventeenlands._fetch_archetype_with_cache(
            "OTJ", "PremierDraft", "ALL_TIME", "All"
        ) == (cards, False)
    assert list(tmp_path.iterdir()) == [cache_path]
    if failure_point in ("tempfile.mkstemp", "os.replace"):
        assert cache_path.read_text(encoding="utf-8") == "[]"


def test_cache_directory_failure_allows_download(mock_session, monkeypatch, tmp_path):
    session, response = mock_session
    response.json.return_value = {"data": [{"name": "Fresh Card"}]}
    monkeypatch.setattr(Seventeenlands, "CACHE_DIR", str(tmp_path / "unavailable"))
    with patch("src.seventeenlands.os.makedirs", side_effect=PermissionError):
        client = Seventeenlands()
    client.session = session
    assert client._fetch_archetype_with_cache(
        "OTJ", "PremierDraft", "ALL_TIME", "All"
    ) == ([{"name": "Fresh Card"}], False)


@pytest.mark.parametrize("payload", [[], {"data": []}])
def test_empty_card_response_is_valid_and_not_cached(
    payload, mock_session, seventeenlands, tmp_path
):
    _, response = mock_session
    response.json.return_value = payload
    assert seventeenlands._fetch_archetype_with_cache(
        "OTJ", "PremierDraft", "ALL_TIME", "All"
    ) == ([], False)
    assert not list(tmp_path.iterdir())


def test_valid_sparse_card_statistics_download(mock_session, seventeenlands):
    _, response = mock_session
    response.json.return_value = {"data": [{
        "name": "Card", "url": None, "ever_drawn_win_rate": "0.6",
        "opening_hand_win_rate": None, "ever_drawn_game_count": "100",
        "drawn_improvement_win_rate": -0.05,
    }]}
    with patch("src.seventeenlands.time.sleep"):
        cards = seventeenlands.download_set_data(
            "OTJ", "PremierDraft", "ALL_TIME", colors=["All"]
        )
    stats = cards["Card"]["deck_colors"]["All Decks"]
    assert stats["gihwr"] == 60.0
    assert stats["ohwr"] == 0.0
    assert stats["iwd"] == -5.0
    assert stats["samples"] == 100


# --- Average picks from the last week ---


def _periods(monkeypatch, seventeenlands, recent):
    """Serves all-time ratings and `recent` for LAST_WEEK; returns the periods asked for."""
    asked = []

    def fetch(set_code, draft_format, time_period, color, user_group="All"):
        asked.append((time_period, color, user_group))
        if time_period == "LAST_WEEK":
            if isinstance(recent, Exception):
                raise recent
            return recent, True
        return [
            {"name": n, "ever_drawn_win_rate": 0.6, "avg_seen": 5.0, "avg_pick": 4.0}
            for n in ("Risen", "Rare", "Gone")
        ], True

    monkeypatch.setattr(seventeenlands, "_fetch_archetype_with_cache", fetch)
    return asked


def test_average_picks_come_from_the_last_week(seventeenlands, monkeypatch):
    recent = [
        {"name": "Risen", "ever_drawn_win_rate": 0.5, "avg_seen": 3.0, "avg_pick": 2.346},
        {"name": "Rare", "avg_pick": None},  # 17Lands shows none under 200 picks
        {"name": "New to the week", "avg_pick": 1.0},
    ]
    asked = _periods(monkeypatch, seventeenlands, recent)
    cards = seventeenlands.download_set_data(
        "MSH", "PremierDraft", "ALL_TIME", ["All Decks", "WU"], "Top"
    )
    assert asked[-1] == ("LAST_WEEK", "All Decks", "Top") and len(asked) == 3
    stats = {n: c["deck_colors"]["All Decks"] for n, c in cards.items()}
    assert {n: s["ata"] for n, s in stats.items()} == {"Risen": 2.35, "Rare": 4.0, "Gone": 4.0}
    # Nothing else changes.
    assert stats["Risen"]["gihwr"] == 60.0 and stats["Risen"]["alsa"] == 5.0
    assert cards["Risen"]["deck_colors"]["WU"]["ata"] == 4.0


@pytest.mark.parametrize("period, colors", [("LAST_TWO_WEEKS", ["All Decks"]), ("LATEST_EVENT", None), ("ALL_TIME", ["WU"])])
def test_other_downloads_keep_their_own_average_picks(seventeenlands, monkeypatch, period, colors):
    asked = _periods(monkeypatch, seventeenlands, [{"name": "Risen", "avg_pick": 1.0}])
    seventeenlands.download_set_data("MSH", "PremierDraft", period, colors)
    assert {p for p, _, _ in asked} == {period}


@pytest.mark.parametrize("error", [requests.ConnectionError("down"), ValueError("bad row")])
def test_all_time_average_picks_stay_if_the_last_week_fails(seventeenlands, monkeypatch, error):
    _periods(monkeypatch, seventeenlands, error)
    cards = seventeenlands.download_set_data("MSH", "PremierDraft", "ALL_TIME", ["All Decks"])
    assert cards["Risen"]["deck_colors"]["All Decks"]["ata"] == 4.0


def _download_with_weekly_picks(mock_session, seventeenlands, picks):
    """Average picks after an all-time download, through the app's own payload checks."""
    session, _ = mock_session

    def get(url, timeout):
        weekly = "time_period=LAST_WEEK" in url
        rows = [
            {"name": name, "ever_drawn_win_rate": 0.6, "avg_pick": pick if weekly else 4.5}
            for name, pick in picks.items()
        ]
        return MagicMock(json=MagicMock(return_value={"data": rows}))

    session.get.side_effect = get
    with patch("src.seventeenlands.time.sleep"):
        cards = seventeenlands.download_set_data("MSH", "PremierDraft", "ALL_TIME", ["All Decks"])
    assert session.get.call_count == 2
    return {name: card["deck_colors"]["All Decks"]["ata"] for name, card in cards.items()}


@pytest.mark.parametrize("invalid", [-4, "-4", 0, 0.001, None])
def test_an_invalid_weekly_pick_keeps_the_all_time_one(mock_session, seventeenlands, invalid):
    picks = {"Risen": 2.346, "Rare": invalid}
    assert _download_with_weekly_picks(mock_session, seventeenlands, picks) == {"Risen": 2.35, "Rare": 4.5}


@pytest.mark.parametrize("invalid", ["NaN", float("nan"), float("inf"), True, "early"])
def test_a_malformed_weekly_response_keeps_every_all_time_pick(mock_session, seventeenlands, invalid):
    picks = {"Risen": 2.346, "Rare": invalid}
    assert _download_with_weekly_picks(mock_session, seventeenlands, picks) == {"Risen": 4.5, "Rare": 4.5}
