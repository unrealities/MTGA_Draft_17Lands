import pytest
from unittest.mock import MagicMock
from src.advisor.engine import DraftAdvisor
from src.advisor.schema import Recommendation


@pytest.fixture
def mock_metrics():
    metrics = MagicMock()
    # get_metrics returns (mean, std)
    metrics.get_metrics.return_value = (55.0, 4.0)
    return metrics


def test_identify_main_colors(mock_metrics):
    pool = [
        {"colors": ["W"], "deck_colors": {"All Decks": {"gihwr": 60.0}}},
        {"colors": ["W"], "deck_colors": {"All Decks": {"gihwr": 60.0}}},
        {"colors": ["U"], "deck_colors": {"All Decks": {"gihwr": 55.0}}},
        {"colors": ["R"], "deck_colors": {"All Decks": {"gihwr": 40.0}}},
    ]
    advisor = DraftAdvisor(mock_metrics, pool)

    # Because White has high WR and multiple cards, it should be top
    assert "W" in advisor.main_colors


@pytest.mark.parametrize(
    "first,second,expected",
    [("B", "U", "UB"), ("U", "B", "UB"), ("G", "W", "WG"), ("R", "G", "RG")],
)
def test_main_archetype_uses_wubrg_key(mock_metrics, first, second, expected):
    """main_archetype is used to look up deck_colors stats, whose keys are
    WUBRG-ordered; it must not be alphabetically sorted (issue #203)."""
    pool = [
        {"colors": [first], "deck_colors": {"All Decks": {"gihwr": 62.0}}}
        for _ in range(4)
    ] + [
        {"colors": [second], "deck_colors": {"All Decks": {"gihwr": 60.0}}}
        for _ in range(3)
    ]
    advisor = DraftAdvisor(mock_metrics, pool)

    assert set(advisor.main_colors[:2]) == {first, second}
    assert advisor.main_archetype == expected


def test_pick_order_does_not_change_the_colors(mock_metrics):
    """A recent pick counts no more than the first one."""

    def cards(color, gihwr):
        return [
            {"colors": [color], "deck_colors": {"All Decks": {"gihwr": gihwr}}}
            for _ in range(3)
        ]

    green, blue = cards("G", 60.0), cards("U", 58.0)
    for pool in (green + blue, blue + green):
        assert DraftAdvisor(mock_metrics, pool).main_colors == ["G", "U"]


def test_analyze_pool(mock_metrics):
    # Establish a definitive "White Lane" by padding the pool > 15 cards
    pool = [
        {
            "colors": ["W"],
            "types": ["Creature"],
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 60.0}},
        }
        for _ in range(15)
    ]

    # Add a black removal spell (not a bomb, just utility)
    pool.append(
        {
            "colors": ["B"],
            "tags": ["removal"],
            "cmc": 4,
            "deck_colors": {"All Decks": {"gihwr": 55.0}},
        }
    )

    # Add a green fixing card
    pool.append(
        {
            "colors": ["G"],
            "tags": ["fixing_ramp"],
            "cmc": 1,
            "deck_colors": {"All Decks": {"gihwr": 65.0}},
        }
    )

    advisor = DraftAdvisor(mock_metrics, pool)

    assert advisor.pool_metrics == {"fixing_count": 1}


def test_calculate_castability_v5(mock_metrics):
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.main_colors = ["W", "U"]
    advisor.pool_metrics = {"fixing_count": 0}

    # On lane card
    assert advisor._calculate_castability_v5({"colors": ["W"]}, pack=2) == (1.0, "")

    # Off lane: one multiplier from pack 2, unless a double pip lacks fixing
    single = {"colors": ["R"], "mana_cost": "{3}{R}"}
    double = {"colors": ["R"], "mana_cost": "{3}{R}{R}"}
    for pack in (2, 3):
        for fixing, expected in (
            (0, (0.01, "Uncastable (Double Pip)")),
            (1, (0.01, "Uncastable (Double Pip)")),
            (2, (0.3, "Off-Color")),
            (3, (0.3, "Off-Color")),
        ):
            advisor.pool_metrics = {"fixing_count": fixing}
            assert advisor._calculate_castability_v5(single, pack) == (0.3, "Off-Color")
            assert advisor._calculate_castability_v5(double, pack) == expected


def test_wheel_chance(mock_metrics):
    advisor = DraftAdvisor(mock_metrics, [])
    # Should wheel if ALSA is greater than the current pick
    pct = advisor._wheel_chance(
        {"deck_colors": {"All Decks": {"alsa": 10.0}}}, pick=2, rank_in_pack=5
    )

    assert pct > 0.0


@pytest.mark.parametrize("pick, pack_size", [(6, 8), (7, 8), (8, 7)])
def test_wheel_chance_needs_nine_cards(mock_metrics, pick, pack_size):
    """A pack with fewer than 9 cards can't come back, whatever the pick."""
    advisor = DraftAdvisor(mock_metrics, [])
    pct = advisor._wheel_chance(
        {"deck_colors": {"All Decks": {"alsa": 8.5}}},
        pick=pick,
        rank_in_pack=5,
        pack_size=pack_size,
    )

    assert pct == 0.0


def test_wheel_chance_allows_last_wheelable_pick(mock_metrics):
    advisor = DraftAdvisor(mock_metrics, [])
    pct = advisor._wheel_chance(
        {"deck_colors": {"All Decks": {"alsa": 8.5}}},
        pick=6,
        rank_in_pack=5,
        pack_size=9,
    )

    assert pct > 0.0


@pytest.mark.parametrize("pack_size, wheels", [(8, False), (9, True)])
def test_evaluate_pack_wheel_chance_uses_pack_size(mock_metrics, pack_size, wheels):
    """Pick 7 of a 14-card pack (8 cards) can't wheel; pick 7 of 15 (9 cards) can."""
    advisor = DraftAdvisor(mock_metrics, [])
    pack = [
        {
            "name": f"Filler{i}",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 50.0, "alsa": 8.5}},
        }
        for i in range(pack_size)
    ]

    recs = advisor.evaluate_pack(pack, current_pick=7)

    assert any(r.wheel_chance > 0 for r in recs) is wheels


def test_wheel_chance_does_not_change_score(mock_metrics):
    """The wheel chance is shown, but a likely wheel isn't marked down."""
    advisor = DraftAdvisor(mock_metrics, [])
    pack = [
        {
            "name": f"Card{i}",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 3,
            "deck_colors": {"All Decks": {"gihwr": 55.0, "alsa": alsa}},
        }
        for i, alsa in enumerate([1.5, 1.5, 1.5, 1.5, 1.5, 12.0, 12.0, 12.0, 12.0])
    ]

    recs = {r.card_name: r for r in advisor.evaluate_pack(pack, current_pick=2)}

    assert recs["Card8"].wheel_chance >= 75.0
    assert recs["Card8"].contextual_score == recs["Card0"].contextual_score


def test_evaluate_pack_elite_detection(mock_metrics):
    # Establish a baseline pool
    pool = [
        {
            "name": "Grizzly Bears",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 55.0}},
        }
    ] * 10
    advisor = DraftAdvisor(mock_metrics, pool)

    # Construct a pack with a massive outlier (Bomb) and filler
    pack = [
        {
            "name": "Bomb",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 4,
            "deck_colors": {"All Decks": {"gihwr": 75.0, "iwd": 5.0, "alsa": 2.0}},
        },
        {
            "name": "Filler1",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 50.0, "iwd": 1.0, "alsa": 4.0}},
        },
        {
            "name": "Filler2",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 50.0, "iwd": 1.0, "alsa": 4.0}},
        },
        {
            "name": "Filler3",
            "colors": ["G"],
            "types": ["Creature"],
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 50.0, "iwd": 1.0, "alsa": 4.0}},
        },
    ]

    recs = advisor.evaluate_pack(pack, current_pick=1)

    assert len(recs) == 4
    assert recs[0].card_name == "Bomb"
    # Elite designation triggers because Z-score > 1.5 and it is on-color
    assert recs[0].is_elite is True


def test_the_rest_of_the_pack_does_not_change_a_cards_own_score(mock_metrics, monkeypatch):
    """Standing out marks a card as elite, but adds nothing to its score."""
    monkeypatch.setattr(DraftAdvisor, "DECK_VALUE_WEIGHT", 0.0)

    def card(name, gihwr):
        return {"name": name, "colors": ["G"], "types": ["Creature"], "cmc": 3, "mana_cost": "{2}{G}",
                "deck_colors": {"All Decks": {"gihwr": gihwr}}}

    def rate(others):
        pack = [card("Best", 63.0)] + [card(f"Filler {i}", others) for i in range(6)]
        return DraftAdvisor(mock_metrics, []).evaluate_pack(pack, 1)[0]

    alone, among_equals = rate(50.0), rate(62.9)
    assert alone.card_name == among_equals.card_name == "Best"
    assert alone.is_elite
    assert alone.contextual_score == among_equals.contextual_score == 80.0  # 50 + 15 x 2 SDs


def test_iwd_does_not_change_a_score(mock_metrics):
    """Two cards that differ only in IWD score the same."""

    def card(name, gihwr, iwd):
        return {"name": name, "colors": ["G"], "types": ["Creature"], "cmc": 3, "mana_cost": "{2}{G}",
                "deck_colors": {"All Decks": {"gihwr": gihwr, "iwd": iwd}}}

    pack = [card("High", 66.0, 9.0), card("Low", 66.0, 0.0)]
    pack += [card(f"Filler {i}", 52.0, 0.0) for i in range(6)]
    recs = {r.card_name: r for r in DraftAdvisor(mock_metrics, []).evaluate_pack(pack, 1)}

    assert recs["High"].z_score > 1.0
    assert recs["High"].contextual_score == recs["Low"].contextual_score
    assert recs["High"].reasoning == recs["Low"].reasoning


def _white_blue_advisor(metrics):
    """An advisor whose pool leads in white-blue."""
    pool = [
        {"colors": ["W"], "deck_colors": {"All Decks": {"gihwr": 62.0}}}
        for _ in range(4)
    ] + [
        {"colors": ["U"], "deck_colors": {"All Decks": {"gihwr": 60.0}}}
        for _ in range(3)
    ]
    advisor = DraftAdvisor(metrics, pool)
    assert advisor.main_archetype == "WU"
    return advisor


def _white_card(name, pair_wr):
    """A white common with a GIH WR of 55 overall and pair_wr in WU decks."""
    return {
        "name": name,
        "colors": ["W"],
        "types": ["Creature"],
        "cmc": 2,
        "rarity": "common",
        "deck_colors": {
            "All Decks": {"gihwr": 55.0},
            "WU": {"gihwr": pair_wr, "samples": 1000},
        },
    }


@pytest.mark.parametrize("samples,expected", [(9000, 63.5), (1000, 57.5), (500, 55.0), (0, 50.0)])
def test_pair_rate_counts_by_its_games(mock_metrics, samples, expected):
    """A pair rate from n games counts n / (n + 1,000), the overall rate the rest."""
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.main_archetype = "WU"
    card = _white_card("Glue", 59.0)
    card["deck_colors"]["WU"]["samples"] = samples

    # The mean is 55 and the SD 4, and a score is 50 + 15 points per SD.
    assert advisor._calculate_base_score(card) == pytest.approx(expected, abs=0.05)


@pytest.mark.parametrize("pick,cards_per_pick", [(1, 1), (13, 1), (1, 2), (7, 2)])
def test_pair_rate_counts_the_same_at_every_pick(mock_metrics, pick, cards_per_pick):
    """The pair's edge is one SD, 15 points. With 1,000 games behind it half of
    it counts, at any pick and in Pick-Two."""
    advisor = _white_blue_advisor(mock_metrics)
    pack = [_white_card("Glue", 59.0), _white_card("Plain", 55.0)]

    recs = advisor.evaluate_pack(pack, pick, cards_per_pick=cards_per_pick)

    glue = next(r for r in recs if r.card_name == "Glue")
    assert "Better in WU (+7.5)" in glue.reasoning


def test_evaluate_pack_counts_the_archetype_edge_once(mock_metrics):
    """A card that does better in the lane's pair gains only through the
    pair's win rate, with no glue or synergy bonus on top, and says so."""
    advisor = _white_blue_advisor(mock_metrics)
    glue, plain = _white_card("Glue", 59.0), _white_card("Plain", 55.0)
    recs = {r.card_name: r for r in advisor.evaluate_pack([glue, plain], 1)}

    # The two cards get the same multipliers, so their scores differ only by
    # their base scores, 57.5 against 50. The old glue bonus added 20 more.
    ratio = advisor._calculate_base_score(glue) / advisor._calculate_base_score(plain)
    assert recs["Glue"].contextual_score == pytest.approx(
        recs["Plain"].contextual_score * ratio, abs=0.1
    )
    assert "Better in WU (+7.5)" in recs["Glue"].reasoning
    assert not any("WU" in r for r in recs["Plain"].reasoning)


def test_pool_needs_add_no_multiplier(mock_metrics):
    """A pool short of creatures, removal, 2-drops and fixing scores each of them
    as any other card of its rating, before value to the deck."""

    def card(name, **fields):
        return {"name": name, "cmc": 4, "mana_cost": "{3}{W}", "colors": ["W"], "types": ["Sorcery"],
                "deck_colors": {"All Decks": {"gihwr": 55.0}}, **fields}

    pack = [
        card("Plain"),
        card("Creature", types=["Creature"]),
        card("Removal", tags=["removal"]),
        card("Two-Drop", cmc=2, mana_cost="{1}{W}", types=["Creature"]),
        card("Fixing", tags=["fixing_ramp"]),
    ]
    advisor = DraftAdvisor(mock_metrics, [card(f"Spell {i}") for i in range(20)])
    advisor.DECK_VALUE_WEIGHT = 0.0
    recs = advisor.evaluate_pack(pack, 6, 2)

    assert len({r.contextual_score for r in recs}) == 1
    assert not any("Needs" in reason for r in recs for reason in r.reasoning)


def test_lane_colors_get_no_bonus(mock_metrics):
    """In pack 1, cards of the same rating score the same in and out of the
    lane, before value to the deck."""
    advisor = _white_blue_advisor(mock_metrics)
    advisor.DECK_VALUE_WEIGHT = 0.0
    pack = [_white_card("On", 55.0), {**_white_card("Off", 55.0), "colors": ["R"]}]
    on, off = advisor.evaluate_pack(pack, 5, 1)

    assert on.contextual_score == off.contextual_score


def test_pack_one_has_no_off_color_penalty(mock_metrics):
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.main_colors = ["W", "U"]
    for cost in ("{1}{B}", "{B}{R}", "{B}{B}"):
        card = {"colors": ["B"], "mana_cost": cost}
        assert advisor._calculate_castability_v5(card, 1) == (1.0, "")
    # From pack 2 it applies.
    card = {"colors": ["B"], "mana_cost": "{1}{B}"}
    assert advisor._calculate_castability_v5(card, 2) == (0.3, "Off-Color")


def _card(name, color, gihwr, cmc=3):
    return {
        "name": name,
        "colors": [color],
        "mana_cost": "{%d}{%s}" % (cmc - 1, color),
        "cmc": cmc,
        "types": ["Creature"],
        "deck_colors": {"All Decks": {"gihwr": gihwr}},
    }


def test_playable_off_color_spell_gives_no_fixing_bonus(mock_metrics):
    # The lone black spell in a WU pool used to trigger a 1.4x bonus in pack 2.
    pool = (
        [_card(f"White {i}", "W", 55.0) for i in range(10)]
        + [_card(f"Blue {i}", "U", 55.0) for i in range(9)]
        + [_card("Splash", "B", 55.0)]
    )
    advisor = DraftAdvisor(mock_metrics, pool)
    advisor.DECK_VALUE_WEIGHT = 0.0
    plain = _card("Plain", "W", 55.0)
    fixer = dict(plain, name="Fixer", tags=["fixing_ramp"])

    recs = advisor.evaluate_pack([plain, fixer], current_pick=6, current_pack=2)
    scores = {r.card_name: r.contextual_score for r in recs}
    assert scores["Fixer"] == scores["Plain"]


# --- Value to the deck (DraftAdvisor._add_deck_value) ---


DECK_VALUE_PACK = [
    _card("Alpha", "W", 60.0),
    _card("Beta", "U", 57.0),
    _card("Gamma", "B", 54.0),
    _card("Delta", "R", 51.0),
]


@pytest.fixture
def deck_values(monkeypatch):
    """Replace the deck values with fixed ones; returns the calls made."""
    monkeypatch.setattr(DraftAdvisor, "_deck_value_memo", (None, None, None))
    calls, values = [], {}

    def fake(pack, pool, metrics):
        calls.append([c["name"] for c in pack])
        return dict(values)

    monkeypatch.setattr("src.advisor.engine.marginal_values", fake)
    return calls, values


def _scores(metrics, pack, weight, monkeypatch, pool=()):
    monkeypatch.setattr(DraftAdvisor, "DECK_VALUE_WEIGHT", weight)
    recs = DraftAdvisor(metrics, list(pool)).evaluate_pack(pack, 3)
    return {r.card_name: r for r in recs}, recs


def test_deck_value_moves_scores_by_pack_sd_times_z(mock_metrics, deck_values, monkeypatch):
    import statistics

    _, values = deck_values
    values.update({"Alpha": 0.0, "Beta": 1.0, "Gamma": 2.0, "Delta": 5.0})
    main, _ = _scores(mock_metrics, DECK_VALUE_PACK, 0.0, monkeypatch)
    blended, recs = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)

    sd_main = statistics.pstdev(r.contextual_score for r in main.values())
    mean_v = statistics.fmean(values.values())
    sd_v = statistics.pstdev(values.values())
    for name, rec in blended.items():
        shift = sd_main * (values[name] - mean_v) / sd_v
        assert rec.contextual_score == pytest.approx(
            main[name].contextual_score + shift, abs=0.05
        )
        # A reason names value to the deck once it moves the card 5 points.
        named = any("for the deck" in reason for reason in rec.reasoning)
        assert named == (abs(shift) >= DraftAdvisor.ARCH_REASON_POINTS)
    assert [r.contextual_score for r in recs] == sorted(
        (r.contextual_score for r in recs), reverse=True
    )


def test_deck_value_without_spread_keeps_scores(mock_metrics, deck_values, monkeypatch):
    _, values = deck_values
    values.update({c["name"]: 0.7 for c in DECK_VALUE_PACK})
    main, _ = _scores(mock_metrics, DECK_VALUE_PACK, 0.0, monkeypatch)
    blended, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    assert {n: r.contextual_score for n, r in blended.items()} == {
        n: r.contextual_score for n, r in main.items()
    }
    assert all(r.reasoning == main[n].reasoning for n, r in blended.items())


def test_deck_value_below_zero_counts_as_zero(mock_metrics, deck_values, monkeypatch):
    _, values = deck_values
    values.update({"Alpha": 2.0, "Beta": 0.0, "Gamma": 0.0, "Delta": 0.0})
    zero, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    values.update({"Beta": -0.5, "Gamma": -3.0})
    monkeypatch.setattr(DraftAdvisor, "_deck_value_memo", (None, None, None))
    negative, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    assert negative == zero


def test_deck_values_all_below_zero_keep_scores(mock_metrics, deck_values, monkeypatch):
    _, values = deck_values
    values.update({"Alpha": -0.1, "Beta": -2.0, "Gamma": 0.0, "Delta": -1.0})
    main, _ = _scores(mock_metrics, DECK_VALUE_PACK, 0.0, monkeypatch)
    blended, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    assert blended == main


def test_deck_value_duplicates_share_a_shift(mock_metrics, deck_values, monkeypatch):
    _, values = deck_values
    values.update({"Alpha": 0.0, "Beta": 3.0})
    pack = [DECK_VALUE_PACK[0], DECK_VALUE_PACK[1], DECK_VALUE_PACK[1]]
    main, _ = _scores(mock_metrics, pack, 0.0, monkeypatch)
    _, recs = _scores(mock_metrics, pack, 1.0, monkeypatch)
    betas = [r.contextual_score for r in recs if r.card_name == "Beta"]
    assert len(betas) == 2 and betas[0] == betas[1]
    assert betas[0] > main["Beta"].contextual_score


def test_deck_value_card_without_a_value_keeps_its_score(
    mock_metrics, deck_values, monkeypatch
):
    _, values = deck_values
    values.update({"Alpha": 0.0, "Beta": 1.0, "Gamma": 2.0})  # no Delta
    main, _ = _scores(mock_metrics, DECK_VALUE_PACK, 0.0, monkeypatch)
    blended, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    assert blended["Delta"].contextual_score == main["Delta"].contextual_score
    assert blended["Gamma"].contextual_score > main["Gamma"].contextual_score


def test_invalid_deck_values_leave_scores_unchanged(mock_metrics, deck_values, monkeypatch):
    _, values = deck_values
    values.update({"Alpha": 1.0, "Beta": float("nan"), "Gamma": None})
    main, _ = _scores(mock_metrics, DECK_VALUE_PACK, 0.0, monkeypatch)
    blended, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    assert blended == main


def test_deck_value_error_keeps_scores(mock_metrics, monkeypatch):
    monkeypatch.setattr(DraftAdvisor, "_deck_value_memo", (None, None, None))

    def broken(*args):
        raise ValueError("no build")

    monkeypatch.setattr("src.advisor.engine.marginal_values", broken)
    main, _ = _scores(mock_metrics, DECK_VALUE_PACK, 0.0, monkeypatch)
    blended, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch)
    assert {n: r.contextual_score for n, r in blended.items()} == {
        n: r.contextual_score for n, r in main.items()
    }


def test_deck_value_is_worked_out_once_a_pick(mock_metrics, deck_values, monkeypatch):
    calls, values = deck_values
    values.update({"Alpha": 0.0, "Beta": 1.0})
    pool = [DECK_VALUE_PACK[2]]
    first, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch, pool)
    again, _ = _scores(mock_metrics, DECK_VALUE_PACK, 1.0, monkeypatch, pool)
    assert len(calls) == 1
    assert {n: r.contextual_score for n, r in again.items()} == {
        n: r.contextual_score for n, r in first.items()
    }
    _scores(mock_metrics, DECK_VALUE_PACK[:3], 1.0, monkeypatch, pool)
    _scores(mock_metrics, DECK_VALUE_PACK[:3], 1.0, monkeypatch, pool + pool)
    assert len(calls) == 3


def test_deck_value_cannot_promote_a_basic_land(mock_metrics, deck_values):
    _, values = deck_values
    values.update({"Alpha": 1.0, "Beta": 2.0, "Forest": 10.0})
    pack = DECK_VALUE_PACK[:2] + [dict(_card("Forest", "G", 50), types=["Basic", "Land"])]
    recs = DraftAdvisor(mock_metrics, []).evaluate_pack(pack, 3)
    forest = next(r for r in recs if r.card_name == "Forest")
    assert forest.contextual_score == 0
    assert forest.reasoning == ["Basic Land (Skip)"]


@pytest.mark.parametrize("pack_number", [2, 3])
@pytest.mark.parametrize("fixers, excluded", [(0, True), (1, True), (2, False)])
def test_deck_value_skips_double_pips_without_two_fixers(
    mock_metrics, deck_values, monkeypatch, pack_number, fixers, excluded
):
    """However much the deck would gain, an unfixed double pip keeps its score."""
    _, values = deck_values
    values.update({"Alpha": 0.0, "Beta": 1.0, "Single": 5.0, "Double": 50.0})
    pack = DECK_VALUE_PACK[:2] + [
        _card("Single", "R", 65.0),
        dict(_card("Double", "R", 65.0), mana_cost="{1}{R}{R}"),
    ]
    pool = [_card(f"{c}{i}", c, 60.0) for c in "WU" for i in range(8)] + [
        {
            "name": f"Dual {i}",
            "colors": ["W", "U"],
            "types": ["Land"],
            "deck_colors": {"All Decks": {"gihwr": 55.0}},
        }
        for i in range(fixers)
    ]

    def advise(weight):
        monkeypatch.setattr(DraftAdvisor, "DECK_VALUE_WEIGHT", weight)
        advisor = DraftAdvisor(mock_metrics, pool)
        assert set(advisor.main_colors[:2]) == {"W", "U"}
        assert advisor.pool_metrics["fixing_count"] == fixers
        recs = advisor.evaluate_pack(pack, 3, current_pack=pack_number)
        return {r.card_name: r for r in recs}

    without, with_value = advise(0.0), advise(1.0)
    double = with_value["Double"]
    moved = double.contextual_score != without["Double"].contextual_score
    assert moved != excluded
    assert (DraftAdvisor.DOUBLE_PIP_REASON in double.reasoning) == excluded
    assert ("Off-Color" in double.reasoning) != excluded
    if excluded:
        assert double.contextual_score == min(r.contextual_score for r in with_value.values())
        # The other off-color card still gets its deck value.
        assert with_value["Single"].contextual_score > without["Single"].contextual_score


def test_deck_value_invalidates_after_in_place_edits(mock_metrics, deck_values):
    from copy import deepcopy

    calls, values = deck_values
    values.update({"Alpha": 0.0, "Beta": 1.0})
    pack = deepcopy(DECK_VALUE_PACK)
    pool = [dict(pack[2], count=1)]
    advisor = DraftAdvisor(mock_metrics, pool)
    advisor.evaluate_pack(pack, 3)
    advisor.evaluate_pack(deepcopy(pack), 3)
    assert len(calls) == 1
    pool[0]["count"] = 2
    advisor.evaluate_pack(pack, 3)
    pack[0]["deck_colors"]["All Decks"]["gihwr"] = 55.0
    advisor.evaluate_pack(pack, 3)
    assert len(calls) == 3


def test_deck_value_favors_the_pools_colors(monkeypatch):
    """With the real builders: of two equal cards, the one in the pool's
    colors gains more than the one outside them."""
    from src.advisor.deck_value import marginal_values

    monkeypatch.setattr(DraftAdvisor, "_deck_value_memo", (None, None, None))
    metrics = MagicMock()
    metrics.get_metrics.return_value = (55.0, 4.0)
    pool = [_card(f"White {i}", "W", 58.0, 2 + i % 4) for i in range(10)] + [
        _card(f"Blue {i}", "U", 58.0, 2 + i % 4) for i in range(10)
    ]
    pack = [_card("On Color", "W", 58.0), _card("Off Color", "R", 58.0)]
    values = marginal_values(pack, pool, metrics)
    assert values["On Color"] > values["Off Color"]

    main, _ = _scores(metrics, pack, 0.0, monkeypatch, pool)
    blended, recs = _scores(metrics, pack, 1.0, monkeypatch, pool)
    gain = {n: blended[n].contextual_score - main[n].contextual_score for n in main}
    assert gain["On Color"] > gain["Off Color"]
    assert recs[0].card_name == "On Color"
