"""Tests for src/deck.py: one main deck plus its sideboard."""

import pytest

from src.advisor.deck_builder import BuildContext
from src.card_logic import copy_deck
from src.deck import Deck


def counts(cards):
    return {c["name"]: c["count"] for c in cards}


def spell(name, count=1, cost="{1}{G}"):
    return {"name": name, "count": count, "types": ["Creature"], "colors": ["G"],
            "mana_cost": cost, "cmc": 2}


def land(name, count=1, win_rate=0.0):
    return {"name": name, "count": count, "types": ["Land"],
            "deck_colors": {"All Decks": {"gihwr": win_rate}}}


def test_from_pool_splits_every_copy_between_main_and_sideboard():
    # The pool lists Bear both stacked and as a separate entry.
    pool = [spell("Bear", 2), spell("Bear"), spell("Elf")]

    deck = Deck.from_pool(pool, {"Bear": 1})

    assert counts(deck.main) == {"Bear": 1}
    assert counts(deck.sideboard) == {"Bear": 2, "Elf": 1}


def test_from_pool_leaves_out_cards_the_pool_lacks():
    deck = Deck.from_pool([spell("Bear")], {"Bear": 3, "Gone": 1})

    assert counts(deck.main) == {"Bear": 1}
    assert counts(deck.sideboard) == {}


def test_drafted_basics_never_reach_the_sideboard():
    forest = {"name": "Forest", "types": ["Land", "Basic"], "count": 2}

    deck = Deck.from_pool([spell("Bear"), forest], {"Forest": 17})

    assert counts(deck.main) == {"Forest": 17}
    assert counts(deck.sideboard) == {"Bear": 1}


def test_moving_copies_to_the_main_deck_takes_them_from_the_sideboard():
    deck = Deck.from_pool([spell("Bear", 3)], {"Bear": 1})

    moved = deck.move_to_main("Bear")

    assert counts(moved.main) == {"Bear": 2}
    assert counts(moved.sideboard) == {"Bear": 1}
    # The deck a background thread may still be reading is unchanged.
    assert counts(deck.main) == {"Bear": 1}
    assert counts(deck.sideboard) == {"Bear": 2}


def test_moving_the_last_copy_removes_the_entry():
    deck = Deck.from_pool([spell("Bear", 2)], {"Bear": 2})

    moved = deck.move_to_sideboard("Bear", 2)

    assert counts(moved.main) == {}
    assert counts(moved.sideboard) == {"Bear": 2}


def test_moving_more_copies_than_there_are_changes_nothing():
    deck = Deck.from_pool([spell("Bear", 2)], {"Bear": 1})

    assert deck.move_to_main("Bear", 2) is deck
    assert deck.move_to_sideboard("Bear", 2) is deck
    assert deck.move_to_main("Not in the pool") is deck


def test_basics_are_free_to_add_and_vanish_when_removed():
    deck = Deck().move_to_main("Forest", 9).move_to_main("Island")

    assert counts(deck.main) == {"Forest": 9, "Island": 1}
    assert [c["colors"] for c in deck.main] == [["G"], ["U"]]

    fewer = deck.move_to_sideboard("Forest", 2)

    assert counts(fewer.main) == {"Forest": 7, "Island": 1}
    assert fewer.sideboard == ()


@pytest.mark.parametrize("name", ["Snow-Covered Island", "Wastes"])
def test_other_basics_are_limited_to_the_copies_in_the_pool(name):
    drafted = {"name": name, "types": ["Land", "Basic"], "colors": []}
    deck = Deck.from_pool([spell("Bear"), drafted], {"Bear": 1})

    assert Deck().move_to_main(name).main == ()
    assert deck.move_to_main(name, 2) is deck

    moved = deck.move_to_main(name)
    assert counts(moved.main) == {"Bear": 1, name: 1}
    assert moved.move_to_main(name) is moved
    assert copy_deck(moved.main, moved.sideboard) == f"Deck\n1 Bear\n1 {name}\n"

    back = moved.move_to_sideboard(name)
    assert counts(back.sideboard) == {name: 1}
    assert copy_deck(back.main, back.sideboard) == (
        f"Deck\n1 Bear\n\nSideboard\n1 {name}\n"
    )


def test_drafted_wastes_survive_import_clear_and_new_picks():
    wastes = {"name": "Wastes", "types": ["Land", "Basic"]}
    deck = Deck.from_lists([spell("Bear"), wastes], [wastes])

    assert counts(deck.sideboard) == {"Wastes": 1}
    assert counts(deck.clear().sideboard) == {"Wastes": 2, "Bear": 1}
    assert counts(deck.add_picks([wastes] * 3).sideboard) == {"Wastes": 2}


def test_auto_lands_keeps_drafted_snow_lands_and_adds_no_more_of_them():
    snow = {"name": "Snow-Covered Forest", "types": ["Land", "Basic"], "colors": ["G"]}
    deck = Deck.from_lists([spell("Bear", 23), snow])

    assert counts(deck.auto_lands().main) == {
        "Bear": 23, "Snow-Covered Forest": 1, "Forest": 16,
    }


def test_auto_lands_replaces_basics_and_fills_to_forty():
    pool = [spell("Green", 12), spell("Blue", 11, "{1}{U}"), land("Dual", 3)]
    deck = Deck.from_pool(pool, {"Green": 12, "Blue": 11, "Dual": 3, "Swamp": 5})

    filled = deck.auto_lands()
    main = counts(filled.main)

    assert sum(main.values()) == 40
    assert main["Dual"] == 3
    assert "Swamp" not in main
    assert main["Forest"] + main["Island"] == 14
    assert min(main["Forest"], main["Island"]) >= 5


def test_auto_lands_moves_the_worst_extra_nonbasics_to_the_sideboard():
    pool = [spell("Bear", 38), land("Dual A", 2, 58.0), land("Dual B", 3, 50.0)]
    deck = Deck.from_pool(pool, {"Bear": 38, "Dual B": 2, "Dual A": 2})

    filled = deck.auto_lands()

    assert counts(filled.main) == {"Bear": 38, "Dual A": 2}
    assert counts(filled.sideboard) == {"Dual B": 3}


def test_auto_lands_ranks_unrated_lands_by_their_estimate():
    estimated = land("New dual")
    estimated["deck_colors"]["All Decks"]["gihwr_estimate"] = 60.0
    deck = Deck.from_lists([spell("Bear", 39), land("Rated", win_rate=45), estimated])

    filled = deck.auto_lands()

    assert counts(filled.main) == {"Bear": 39, "New dual": 1}
    assert counts(filled.sideboard) == {"Rated": 1}


def test_auto_lands_without_spells_changes_nothing():
    deck = Deck().move_to_main("Forest", 17)

    assert deck.auto_lands() is deck


def test_from_lists_counts_stacked_and_single_entries():
    forest = {"name": "Forest", "types": ["Land", "Basic"]}

    deck = Deck.from_lists(
        [spell("Bear", 2), {"name": "Bear", "types": ["Creature"]}, forest],
        [spell("Elf"), forest],
    )

    assert counts(deck.main) == {"Bear": 3, "Forest": 1}
    assert counts(deck.sideboard) == {"Elf": 1}
    assert deck.size == 4
    assert [c["name"] for c in deck.spells] == ["Bear"]


def test_new_picks_go_to_the_sideboard():
    deck = Deck.from_lists([spell("Bear")])
    pool = [spell("Bear"), spell("Bear"), spell("Elf"), {"name": "Forest"}]

    grown = deck.add_picks(pool)

    assert counts(grown.main) == {"Bear": 1}
    assert counts(grown.sideboard) == {"Bear": 1, "Elf": 1}
    assert grown.add_picks(pool) is grown


def test_clear_moves_everything_but_basics_to_the_sideboard():
    deck = Deck.from_lists([spell("Bear", 2), land("Dual")], [spell("Bear")])
    deck = deck.move_to_main("Forest", 16).clear()

    assert deck.main == ()
    assert counts(deck.sideboard) == {"Bear": 3, "Dual": 1}


def test_scoring_inputs_survive_land_edits_and_new_picks():
    context = BuildContext(("G", "U", "R"), (), 42)
    pool = [spell("Bear", 23), land("Dual", 2), spell("Elf")]
    deck = Deck.from_lists([spell("Bear", 23), land("Dual")], [land("Dual")], context)

    assert deck.move_to_main("Forest").build_context == context
    assert deck.move_to_main("Dual").build_context == context
    assert deck.move_to_sideboard("Dual").build_context == context
    assert deck.auto_lands().build_context == context
    assert deck.add_picks(pool).build_context == context


def test_scoring_inputs_are_dropped_when_spells_change():
    context = BuildContext(("G",), (), 42)
    deck = Deck.from_lists([spell("Bear")], [spell("Elf")], context)

    assert deck.move_to_main("Elf").build_context is None
    assert deck.move_to_sideboard("Bear").build_context is None
    assert deck.clear().build_context is None


def test_stats_count_every_copy():
    deck = Deck.from_lists(
        [
            {"name": "Elf", "count": 3, "types": ["Creature", "Elf", "Druid"], "cmc": 1,
             "mana_cost": "{G}", "tags": ["fixing_ramp"]},
            {"name": "Bolt", "count": 2, "types": ["Instant"], "cmc": 3,
             "mana_cost": "{1}{R}{R}", "tags": ["removal"]},
            {"name": "Forest", "count": 10, "types": ["Land", "Basic"]},
        ]
    )

    stats = deck.stats()

    assert stats.metrics.total_cards == 15
    assert stats.metrics.creature_count == 3
    assert stats.metrics.noncreature_count == 2
    assert stats.metrics.cmc_average == 1.8
    assert stats.color_pips == {"W": 0, "U": 0, "B": 0, "R": 4, "G": 3}
    assert stats.tags == {"fixing_ramp": 3, "removal": 2}
    assert stats.creature_types == {"Elf": 3, "Druid": 3}


def test_color_pips_pay_hybrid_mana_with_a_color_the_deck_plays():
    hybrid = spell("Hybrid", 2, "{G/U}{G/U}")
    green = spell("Green", 1, "{G}")

    assert Deck.from_lists([hybrid, green]).stats().color_pips == {
        "W": 0, "U": 0, "B": 0, "R": 0, "G": 5,
    }


def test_color_pips_prefer_the_colors_an_imported_build_was_scored_in():
    context = BuildContext(("U", "R"), (), 42)
    deck = Deck.from_lists([spell("Hybrid", 2, "{G/U}")], [], context)

    assert deck.stats().color_pips["U"] == 2
    assert deck.stats().color_pips["G"] == 0
