import pytest
from unittest.mock import patch
from src.advisor.deck_builder import optimize_deck


class Metrics:
    """The format's mean GIH win rate and its spread."""

    def get_metrics(self, colors, field):
        return 55.0, 3.0


METRICS = Metrics()


@pytest.fixture
def base_deck_and_sb():
    # Create a perfectly legal 40 card deck: 17 Lands, 23 Spells
    base_deck = [
        {"name": f"Forest {i}", "types": ["Land", "Basic"], "count": 1, "colors": ["G"]}
        for i in range(17)
    ]
    base_deck += [
        {
            "name": f"Bear {i}",
            "types": ["Creature"],
            "count": 1,
            "mana_cost": "{1}{G}",
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 55.0}},
        }
        for i in range(22)
    ]

    # Add one clunky 7-drop spell to the main deck
    base_deck.append(
        {
            "name": "Clunky Behemoth",
            "types": ["Creature"],
            "count": 1,
            "mana_cost": "{6}{G}",
            "cmc": 7,
            "deck_colors": {"All Decks": {"gihwr": 51.0}},
        }
    )

    # Sideboard containing a premium, cheap spell
    base_sb = [
        {
            "name": "Premium 2-Drop",
            "types": ["Creature"],
            "count": 1,
            "mana_cost": "{1}{G}",
            "cmc": 2,
            "deck_colors": {"All Decks": {"gihwr": 60.0}},
        }
    ]

    return base_deck, base_sb


def fake_stats(deck, iterations):
    return {"cast_t2": 50, "iterations": iterations, "size": len(deck)}


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_swaps_worst_spell_for_best_sideboard_spell(
    mock_sim, base_deck_and_sb
):
    """Power Up: with one color and one sideboard spell, the swap that raises the
    deck score most cuts the lowest-rated spell. No simulation chooses."""
    base_deck, base_sb = base_deck_and_sb

    final_deck, final_sb, final_stats, opt_note = optimize_deck(
        base_deck=base_deck, base_sb=base_sb, archetype_key="G", colors=["G"], metrics=METRICS
    )

    final_names = [c["name"] for c in final_deck]
    sb_names = [c["name"] for c in final_sb]

    assert sum(c.get("count", 1) for c in final_deck) == 40
    assert "Premium 2-Drop" in final_names
    assert "Clunky Behemoth" not in final_names
    assert sb_names == ["Clunky Behemoth"]
    assert opt_note == "Optimized: Power Up (-Clunky Behemoth, +Premium 2-Drop)"

    # Only the result is simulated, for display.
    mock_sim.assert_called_once()
    assert final_stats["iterations"] == 10000


def spell(name, wr, cost="{1}{G}", pair_wr=None, **card):
    ratings = {"All Decks": {"gihwr": wr}}
    if pair_wr is not None:
        ratings["G"] = {"gihwr": pair_wr}
    return {
        "name": name,
        "types": ["Creature"],
        "count": 1,
        "mana_cost": cost,
        "cmc": 2,
        "deck_colors": ratings,
        **card,
    }


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_tries_the_lowest_rated_by_archetype(mock_sim, base_deck_and_sb):
    """The archetype's rate picks which five spells are tried; the deck score,
    which reads overall rates, picks among them."""
    base_deck, base_sb = base_deck_and_sb
    for i in range(5):  # five spells the archetype rates below the Behemoth
        base_deck[17 + i] = spell(f"Bear {i}", 54.0 if i == 3 else 55.0, pair_wr=45.0)

    _, _, _, opt_note = optimize_deck(base_deck, base_sb, "G", ["G"], METRICS)

    # The first swap: the Behemoth isn't among the five tried
    assert opt_note.startswith("Optimized: Power Up (-Bear 3, +Premium 2-Drop")


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_prefers_a_smaller_upgrade_that_drops_a_splash(
    mock_sim, base_deck_and_sb
):
    """The lowest-rated spell isn't cut when losing a splash is worth more."""
    base_deck, base_sb = base_deck_and_sb
    for i in range(9):  # two main colors, then one red card
        base_deck[17 + i] = spell(f"Bird {i}", 55.0, "{1}{U}", colors=["U"])
    base_deck[17 + 9] = spell("Red Splash", 52.0, "{1}{R}", colors=["R"])

    _, _, _, opt_note = optimize_deck(
        base_deck, base_sb, "UG", ["G", "U", "R"], METRICS
    )

    assert opt_note == "Optimized: Power Up (-Red Splash, +Premium 2-Drop)"


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_imported_soup_keeps_three_main_colors(mock_sim, monkeypatch):
    """Cutting one red card leaves three main colors and lowers Soup's Power.
    The same swap saves a splash penalty for a deck built with red as a splash.
    """
    from src.advisor import deck_builder as db

    pool = (
        [spell("Bear", 55.0, colors=["G"])] * 11
        + [spell("Bird", 55.0, "{1}{U}", colors=["U"])] * 10
        + [spell("Burn", 54.0, "{1}{R}", colors=["R"])] * 2
        + [spell("Artifact", 53.0, "{2}", colors=[])]
    )
    monkeypatch.setattr(db, "GLOBAL_DECK_CACHE", {})
    monkeypatch.setattr(db, "identify_top_pairs", lambda *args: [])
    soup, _sixteen_lands = db.suggest_deck(pool, METRICS, None).values()
    deck, sb = soup["deck_cards"], soup["sideboard_cards"]
    context = soup["build_context"]
    assert context == db.BuildContext(("U", "R", "G"), (), len(pool))
    args = deck, sb, "UG", soup["colors"], METRICS
    custom, _, _, _ = optimize_deck(*args)
    assert context.score(custom, METRICS)[0] < soup["rating"]

    optimized, _, _, _ = optimize_deck(*args, build_context=context)
    assert optimized == deck

    splash = db.BuildContext(("G", "U", "R"), ("R",), len(pool))
    optimized, _, _, _ = optimize_deck(*args, build_context=splash)
    assert optimized == custom


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_no_swap_message_only_covers_the_checked_candidates(mock_sim, base_deck_and_sb):
    deck, _ = base_deck_and_sb
    sb = [spell(f"Pair favorite {i}", 50.0, pair_wr=60.0) for i in range(5)]
    sb.append(spell("Sixth", 58.0, pair_wr=56.0))
    unchanged, _, _, note = optimize_deck(deck, sb, "G", ["G"], METRICS)
    assert unchanged == deck
    assert note == "None of the swaps checked improved the deck score."

    # The sixth card improves the deck once it enters the top five.
    improved, _, _, _ = optimize_deck(deck, sb[1:], "G", ["G"], METRICS)
    assert any(c["name"] == "Sixth" for c in improved)


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_tries_the_next_best_when_the_best_lowers_the_score(
    mock_sim, base_deck_and_sb
):
    """The archetype's favorite is worse overall, so the next spell comes in."""
    base_deck, base_sb = base_deck_and_sb
    base_sb.append(spell("Pair Favorite", 50.0, pair_wr=65.0))

    _, final_sb, _, opt_note = optimize_deck(base_deck, base_sb, "G", ["G"], METRICS)

    assert opt_note == "Optimized: Power Up (-Clunky Behemoth, +Premium 2-Drop)"
    assert [c["name"] for c in final_sb] == ["Pair Favorite", "Clunky Behemoth"]


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_never_brings_in_an_unrated_spell(mock_sim, base_deck_and_sb):
    """The score leaves unrated spells out of its average, so one would look
    like an upgrade on any weak spell."""
    base_deck, _ = base_deck_and_sb

    final_deck, _, _, opt_note = optimize_deck(
        base_deck, [spell("Unknown", 0.0)], "G", ["G"], METRICS
    )

    assert final_deck == base_deck
    assert "swaps checked" in opt_note


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_skips_uncastable_and_land_sideboard_cards(
    mock_sim, base_deck_and_sb
):
    """Off-color spells and lands in the sideboard are never swapped in; with
    nothing to bring in, the deck is unchanged but still simulated."""
    base_deck, _ = base_deck_and_sb
    base_sb = [
        {
            "name": "Off-Color Bomb",
            "types": ["Creature"],
            "count": 1,
            "mana_cost": "{1}{R}{R}",
            "cmc": 3,
            "deck_colors": {"All Decks": {"gihwr": 70.0}},
        },
        {
            "name": "Utility Land",
            "types": ["Land"],
            "count": 1,
            "deck_colors": {"All Decks": {"gihwr": 65.0}},
        },
    ]

    final_deck, final_sb, final_stats, opt_note = optimize_deck(
        base_deck, base_sb, "G", ["G"], METRICS
    )

    assert final_deck == base_deck
    assert final_sb == base_sb
    assert final_stats is not None
    assert "swaps checked" in opt_note


@pytest.mark.parametrize("sb_wr", [51.0, 50.0])
@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_keeps_deck_when_best_sideboard_spell_rates_no_higher(
    mock_sim, base_deck_and_sb, sb_wr
):
    """The swap is made only if the incoming spell rates strictly higher than
    the spell it would cut (51.0 here); a tie or worse leaves the deck as is."""
    base_deck, base_sb = base_deck_and_sb
    base_sb[0]["deck_colors"] = {"All Decks": {"gihwr": sb_wr}}

    final_deck, final_sb, final_stats, opt_note = optimize_deck(
        base_deck, base_sb, "G", ["G"], METRICS
    )

    assert final_deck == base_deck
    assert final_sb == base_sb
    assert final_stats is not None
    assert "swaps checked" in opt_note


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_merges_counts(mock_sim, base_deck_and_sb):
    """A cut copy joins its copies in the sideboard; an added copy joins its
    copies in the deck."""
    base_deck, base_sb = base_deck_and_sb
    base_deck = base_deck[:17] + base_deck[18:]  # drop Bear 0: 39 cards
    base_deck.append({**base_sb[0], "count": 1})  # one Premium already in: 40
    base_sb = [
        {**base_sb[0], "count": 1},
        {
            "name": "Clunky Behemoth",
            "types": ["Creature"],
            "count": 2,
            "mana_cost": "{6}{G}",
            "cmc": 7,
            "deck_colors": {"All Decks": {"gihwr": 51.0}},
        },
    ]

    final_deck, final_sb, _, _ = optimize_deck(base_deck, base_sb, "G", ["G"], METRICS)

    deck_counts = {c["name"]: c.get("count", 1) for c in final_deck}
    sb_counts = {c["name"]: c.get("count", 1) for c in final_sb}
    assert deck_counts["Premium 2-Drop"] == 2
    assert "Clunky Behemoth" not in deck_counts
    assert sb_counts == {"Clunky Behemoth": 3}
    # The inputs are not mutated.
    assert base_sb[1]["count"] == 2


def test_optimize_deck_rejects_invalid_deck_sizes():
    """Verify the optimizer instantly bails if given an illegal deck size."""
    # Pass a deck with only 10 cards
    deck = [{"name": "Card", "count": 10}]
    final_deck, final_sb, final_stats, opt_note = optimize_deck(
        deck, [], "All Decks", ["W"], METRICS
    )

    assert final_stats is None
    assert final_deck == deck


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimization_only_compares_known_win_rates(mock_sim, base_deck_and_sb):
    deck, sb = base_deck_and_sb
    deck[-1]["deck_colors"] = {"All Decks": {"gihwr": None}}
    sb[0]["deck_colors"] = {"G": {"gihwr": "0.0"}, "All Decks": {"gihwr": 61}}
    new_deck, _, _, _ = optimize_deck(deck, sb, "G", ["G"], METRICS)
    assert deck[-1] in new_deck
    assert any(c["name"] == sb[0]["name"] for c in new_deck)


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_swaps_until_no_swap_helps(mock_sim, base_deck_and_sb):
    """One press makes every improving swap, names each, and simulates once."""
    base_deck, base_sb = base_deck_and_sb
    base_sb += [spell("Second Best", 58.0), spell("Third Best", 57.0), spell("Worse", 50.0)]

    final_deck, final_sb, _, note = optimize_deck(base_deck, base_sb, "G", ["G"], METRICS)

    names = {c["name"] for c in final_deck}
    assert {"Premium 2-Drop", "Second Best", "Third Best"} <= names
    assert not {"Clunky Behemoth", "Worse"} & names
    assert sum(c["count"] for c in final_deck) == 40
    assert sum(c["count"] for c in final_sb) == 4
    assert note.startswith("Optimized: Power Up (-Clunky Behemoth, +Premium 2-Drop; -Bear ")
    assert note.count("; ") == 2
    mock_sim.assert_called_once()

    # Nothing is left for a second press
    again, _, _, note = optimize_deck(final_deck, final_sb, "G", ["G"], METRICS)
    assert again == final_deck
    assert "swaps checked" in note


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_finishes_before_custom_deck_resorts_tied_sideboard(mock_sim):
    """After the first swap, A ties Terrible 4 for the last sideboard slot."""
    deck = [{"name": "Forest", "types": ["Land"], "count": 17}]
    deck += [spell("A", 54, pair_wr=48)]
    deck += [spell(name, 55, pair_wr=52) for name in "BCDE"]
    deck += [spell("F", 51, pair_wr=53)]
    deck += [spell(name, 55) for name in "GHIJKLMNOPQRSTUVW"]
    sb = [spell("Premium", 60)]
    sb += [spell(f"Terrible {i}", 50) for i in range(4)]
    sb += [spell("Terrible 4", 50, pair_wr=48)]

    final, remaining, _, note = optimize_deck(deck, sb, "G", ["G"], METRICS)

    # Custom Deck sorts both sides before the player can press Optimize again.
    def display_order(card):
        return card.get("cmc", 0), card["name"]

    shown = sorted(final, key=display_order)
    shown_sb = sorted(remaining, key=display_order)
    again, again_sb, _, _ = optimize_deck(shown, shown_sb, "G", ["G"], METRICS)
    assert again == shown
    assert again_sb == shown_sb
    assert "-A, +Premium; -F, +A" in note
    assert {c["name"] for c in remaining} == {"F", *(f"Terrible {i}" for i in range(5))}


@pytest.mark.parametrize("reverse", [False, True])
@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_breaks_main_deck_rating_ties_by_mana_value(mock_sim, reverse):
    """Only the cheaper of two spells tied for fifth is worth replacing."""
    deck = [{"name": "Forest", "types": ["Land"], "count": 17}]
    deck += [spell(name, 55, pair_wr=48) for name in "BCDE"]
    deck += [
        spell("Archer", 55, "{3}{G}", pair_wr=50, cmc=4),
        spell("Wolf", 51, pair_wr=50),
        spell("Filler", 55, count=17),
    ]
    if reverse:
        deck.reverse()
    final, remaining, _, _ = optimize_deck(
        deck, [spell("Bear", 54)], "G", ["G"], METRICS
    )

    assert [c["name"] for c in remaining] == ["Wolf"]
    assert sum(c["count"] for c in final) == 40


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_follows_the_deck_colors_between_swaps(mock_sim, base_deck_and_sb):
    """Once the only red spell is cut, red sideboard spells no longer fit."""
    base_deck, base_sb = base_deck_and_sb
    base_deck[-1] = spell("Red Splash", 50.0, "{1}{R}", colors=["R"])
    base_sb.append(spell("Red Card", 59.0, "{1}{R}", colors=["R"]))

    final_deck, final_sb, _, note = optimize_deck(
        base_deck, base_sb, "RG", ["G", "R"], METRICS
    )

    assert note == "Optimized: Power Up (-Red Splash, +Premium 2-Drop)"
    assert {c["name"] for c in final_sb} == {"Red Splash", "Red Card"}


@patch("src.advisor.deck_builder.simulate_deck", side_effect=fake_stats)
def test_optimize_deck_without_ratings_says_so(mock_sim, base_deck_and_sb):
    base_deck, base_sb = base_deck_and_sb
    unrated = [{**c, "deck_colors": {}} for c in base_deck]
    final_deck, _, _, note = optimize_deck(unrated, base_sb, "G", ["G"], METRICS)
    assert final_deck == unrated
    assert note == "Optimized: no main-deck spell has a win rate to compare"
