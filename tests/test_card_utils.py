import copy

from src.advisor.deck_builder import get_sideboard
from src.card_utils import stack_cards


def _card(name):
    return {
        "name": name,
        "types": ["Creature"],
        "deck_colors": {"All Decks": {"gihwr": 55.0}},
    }


def test_stack_cards_counts_copies_and_leaves_the_input_unchanged():
    pool = [_card("Bear"), _card("Elf"), _card("Bear")]
    before = copy.deepcopy(pool)

    stacked = stack_cards(pool)
    stacked[0]["count"] += 1

    assert [(c["name"], c["count"]) for c in stacked] == [("Bear", 3), ("Elf", 1)]
    assert pool == before


def test_stack_cards_does_not_copy_the_statistics():
    """Copying every archetype's statistics made scoring a pack several times slower."""
    card = _card("Bear")

    assert stack_cards([card])[0]["deck_colors"] is card["deck_colors"]


def test_get_sideboard_leaves_the_pool_and_deck_unchanged():
    pool = [_card("Bear"), _card("Bear"), _card("Elf")]
    deck = stack_cards([pool[0]])
    before = copy.deepcopy((pool, deck))

    sideboard = get_sideboard(pool, deck)
    sideboard[0]["count"] += 1

    assert [(c["name"], c["count"]) for c in sideboard] == [("Bear", 2), ("Elf", 1)]
    assert (pool, deck) == before
