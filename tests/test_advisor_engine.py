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

    assert advisor.pool_metrics["early_plays"] == 15
    assert advisor.pool_metrics["hard_removal_count"] == 1
    assert advisor.pool_metrics["fixing_count"] == 1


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
    # Elite designation triggers because Z-score > 1.5, IWD > 4.5, and it is on-color
    assert recs[0].is_elite is True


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


@pytest.mark.parametrize(
    "pick,expected", [(1, 59.7), (13, 68.1), (15, 69.5), (30, 69.5)]
)
def test_archetype_weight_ramps_within_the_pack(mock_metrics, pick, expected):
    """The archetype's edge is weighted 0.65 at a pack's first pick and 1.21 at
    its 13th, the last choice in a 14-card pack. It stops at 1.3, at pick 15."""
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.main_archetype = "WU"
    card = _white_card("Glue", 59.0)

    # The mean is 55 and the SD 4, and a score is 50 + 15 points per SD.
    # Pick 1: 55 + 0.647 * (59 - 55) = 57.6, 0.65 SD up: 50 + 0.65 * 15 = 59.7.
    # Pick 13: 55 + 1.207 * (59 - 55) = 59.8, 1.21 SD up: 50 + 1.21 * 15 = 68.1.
    # Pick 15: 55 + 1.3 * (59 - 55) = 60.2, 1.3 SD up: 50 + 1.3 * 15 = 69.5.
    assert advisor._calculate_weighted_score(card, pick) == pytest.approx(
        expected, abs=0.05
    )


@pytest.mark.parametrize("samples,expected", [(1000, 69.5), (500, 69.5), (9, 50.0)])
def test_pair_rate_counts_in_full_from_ten_games(mock_metrics, samples, expected):
    """A pair rate isn't shrunk toward the overall one for having few games.
    Under 10 games it isn't used at all, and the card scores its overall rate."""
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.main_archetype = "WU"
    card = _white_card("Glue", 59.0)
    card["deck_colors"]["WU"]["samples"] = samples

    assert advisor._calculate_weighted_score(card, 15) == pytest.approx(
        expected, abs=0.05
    )


@pytest.mark.parametrize(
    "pick,cards_per_pick,points",
    [(1, 1, 9.7), (6, 1, 13.2), (1, 2, 9.7), (6, 2, 16.7), (7, 2, 18.1)],
)
def test_pick_two_weighs_a_pick_by_the_cards_gone(
    mock_metrics, pick, cards_per_pick, points
):
    """Pick-Two drafts take two cards a pick, so their pick 6 weighs the
    archetype like pick 11 of a one-card draft: 10 cards have left the pack."""
    advisor = _white_blue_advisor(mock_metrics)
    pack = [_white_card("Glue", 59.0), _white_card("Plain", 55.0)]

    recs = advisor.evaluate_pack(pack, pick, cards_per_pick=cards_per_pick)

    # The edge is one SD, so it scores 15 points times the weight: 0.647 at
    # pick 1, 0.88 at pick 6, 1.113 at pick 11 and 1.207 at pick 13.
    glue = next(r for r in recs if r.card_name == "Glue")
    assert f"Better in WU (+{points})" in glue.reasoning


def test_evaluate_pack_counts_the_archetype_edge_once(mock_metrics):
    """A card that does better in the lane's pair gains only through the
    archetype weight, with no glue or synergy bonus on top, and says so."""
    advisor = _white_blue_advisor(mock_metrics)
    glue, plain = _white_card("Glue", 59.0), _white_card("Plain", 55.0)
    recs = {r.card_name: r for r in advisor.evaluate_pack([glue, plain], 1)}

    # The two cards get the same multipliers, so their scores differ only by
    # their base scores, 59.7 against 50. The old glue bonus added 20 more.
    ratio = advisor._calculate_weighted_score(
        glue, 1
    ) / advisor._calculate_weighted_score(plain, 1)
    assert recs["Glue"].contextual_score == pytest.approx(
        recs["Plain"].contextual_score * ratio, abs=0.1
    )
    assert "Better in WU (+9.7)" in recs["Glue"].reasoning
    assert not any("WU" in r for r in recs["Plain"].reasoning)


def test_composition_bonus_heuristics(mock_metrics):
    advisor = DraftAdvisor(mock_metrics, [])

    # Setup pool metrics to trigger specific heuristic thresholds
    advisor.pool_metrics = {
        "creature_count": 5,
        "fixing_count": 0,
        "off_color_playables": 2,
        "hard_removal_count": 1,
        "early_plays": 2,
    }
    advisor.TOTAL_PICKS = 45
    advisor.pool = [1] * 20  # Simulate mid-draft (Pick 20)

    # 1. An expensive card is judged like any other, however many the pool has
    assert advisor._calculate_composition_bonus(
        {"cmc": 6, "types": ["Sorcery"]}, pack=2
    ) == (1.0, "")

    # 2. Creature Quota Bonus
    mult, reason = advisor._calculate_composition_bonus(
        {"cmc": 3, "types": ["Creature"]}, pack=2
    )
    assert mult == 1.25
    assert "Critical: Needs Creatures" in reason

    # 3. Fixing Hunger (Because off_color_playables > fixing_count)
    mult, reason = advisor._calculate_composition_bonus({"types": ["Land"]}, pack=2)
    assert mult == 1.4
    assert "Critical: Needs Fixing" in reason

    # 4. Removal Hunger
    mult, reason = advisor._calculate_composition_bonus({"tags": ["removal"]}, pack=2)
    assert mult == 1.3
    assert "Critical: Needs Removal" in reason

    # 5. Removal past the need is judged like any other card, however much the pool has
    advisor.pool_metrics["hard_removal_count"] = 7
    assert advisor._calculate_composition_bonus(
        {"cmc": 3, "types": ["Instant"], "tags": ["removal"]}, pack=2
    ) == (1.0, "")


@pytest.mark.parametrize("pack", [1, 2, 3])
def test_fixing_gets_no_bonus_without_a_need(mock_metrics, pack):
    """Only 'Critical: Needs Fixing' raises a fixing card's score."""
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.pool_metrics = {
        "fixing_count": 3,
        "off_color_playables": 1,
    }

    assert advisor._calculate_composition_bonus(
        {"types": ["Land"], "colors": ["W", "U"]}, pack=pack
    ) == (1.0, "")


def test_pack_one_has_no_off_color_penalty(mock_metrics):
    advisor = DraftAdvisor(mock_metrics, [])
    advisor.main_colors = ["W", "U"]
    for cost in ("{1}{B}", "{B}{R}", "{B}{B}"):
        card = {"colors": ["B"], "mana_cost": cost}
        assert advisor._calculate_castability_v5(card, 1) == (1.0, "")
    # From pack 2 it applies.
    card = {"colors": ["B"], "mana_cost": "{1}{B}"}
    assert advisor._calculate_castability_v5(card, 2) == (0.3, "Off-Color")


# --- Value to the deck (DraftAdvisor._add_deck_value) ---


def _card(name, color, gihwr, cmc=3):
    return {
        "name": name,
        "colors": [color],
        "mana_cost": "{%d}{%s}" % (cmc - 1, color),
        "cmc": cmc,
        "types": ["Creature"],
        "deck_colors": {"All Decks": {"gihwr": gihwr}},
    }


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
