"""
tests/test_simulator.py
Unit tests for the Numba-optimized Monte Carlo Simulator.
Verifies bitwise mana logic, mulligan algorithms, and castability metrics.
"""

import itertools
import random

import pytest
from src.advisor.simulator import (
    simulate_deck,
    _parse_deck_to_arrays,
    parse_mana_cost,
    MAX_PIPS,
)

# --- HELPER FACTORY ---


def make_card(
    name, count=1, cmc=0, types=None, mana_cost="", colors=None, text="", tags=None
):
    """Helper to generate a dictionary matching the app's internal Card schema."""
    return {
        "name": name,
        "count": count,
        "cmc": cmc,
        "types": types or [],
        "mana_cost": mana_cost,
        "colors": colors or [],
        "oracle_text": text,
        "tags": tags or [],
    }


# --- TESTS ---


@pytest.mark.parametrize("text, colors, expected", [
    ("{T}: Add {G}.", ["G"], 16),
    ("Add one mana of any color", [], 31),
    ("Add one mana of any one color", [], 31),
    ("Add {R} or {G}", [], 24),
    ("{U}, {T}: Add {W}{W}.", [], 1),
    ("Add {C}.", ["U"], 0),
    ("", ["G"], 16),
])
def test_ramp_produced_colors_follow_rules_text(text, colors, expected):
    deck = [
        make_card("Ramp", tags=["fixing_ramp"], text=text, colors=colors),
        make_card("Filler", count=39),
    ]
    arrays = _parse_deck_to_arrays(deck)
    assert arrays.is_ramp[0]
    assert arrays.mana_produced[0] == expected


FETCH = "{T}, Sacrifice this land: Search your library for a basic land card, put it onto the battlefield tapped, then shuffle."
FAMILY = (
    "When this land enters, sacrifice it. When you do, search your library for a basic "
    "Island, Swamp, or Mountain card, put it onto the battlefield tapped, then shuffle "
    "and you gain 1 life."
)
W, U, B, R, G = 1, 2, 4, 8, 16


@pytest.mark.parametrize("text, colors, expected", [
    # Lands that fetch a basic make the colors of this deck's basics (B and G)
    (FETCH, [], B | G),
    (FAMILY, [], B),
    ("{T}, Pay 1 life, Sacrifice this land: Search your library for a Swamp or "
     "Mountain card, put it onto the battlefield, then shuffle.", [], B),
    # ... but not when the search costs mana or only finds a card for the hand
    ("{T}: Add {C}.\n{1}, {T}, Sacrifice this land: Search your library for a basic land "
     "card, put it onto the battlefield tapped, then shuffle.", [], 0),
    ("{T}: Add {C}.\nBasic landcycling {1} ({1}, Discard this card: Search your library "
     "for a basic land card, reveal it, put it into your hand, then shuffle.)", [], 0),
    # A color chosen as the land enters
    ("This land enters tapped. As it enters, choose a color.\n"
     "{T}: Add one mana of the chosen color.", [], 31),
    # Colored mana that costs as much mana as it makes is not a source
    ("{T}: Add {C}.\n{1}, {T}: Add one mana of any color.", [], 0),
    ("{T}: Add {C}.\n{4}, {T}: Create a Treasure token.", [], 0),
    ("{T}: Add {R}.\n{3}{R}, {T}: Create two Treasure tokens.", ["R"], R),
    # Unchanged readings
    ("{T}: Add one mana of any color.", [], 31),
    ("({T}: Add {W} or {U}.)\nThis land enters tapped.", ["U", "W"], W | U),
    ("{T}: Add {G}.\n{G}, {T}: Surveil 2.", ["G"], G),
    ("{T}: Add {C}.", [], 0),
    ("", ["G"], G),
])
def test_land_colors_follow_rules_text(text, colors, expected):
    deck = [
        make_card("Test Land", types=["Land"], text=text, colors=colors),
        make_card("Swamp", count=8, types=["Land"], colors=["B"]),
        make_card("Forest", count=8, types=["Land", "Basic"], colors=["G"]),
        make_card("Filler", count=23, cmc=6, mana_cost="{6}"),
    ]
    assert _parse_deck_to_arrays(deck).mana_produced[0] == expected


def test_green_dork_cannot_fix_blue_spells():
    deck = [
        make_card("Forest", count=17, types=["Land"], colors=["G"]),
        make_card("Green Dork", cmc=1, mana_cost="{G}", types=["Creature"],
                  colors=["G"], tags=["fixing_ramp"], text="{T}: Add {G}."),
        make_card("Blue Spell", count=22, cmc=4, mana_cost="{3}{U}", types=["Creature"]),
    ]
    assert simulate_deck(deck, iterations=2000)["cast_t4"] == 0.0


def _cast_with_fixed_order(deck, seen, turn):
    import numpy as np
    from src.advisor.simulator import _castable_on_turn, MAX_SOURCES

    arrays = _parse_deck_to_arrays(deck)
    return _castable_on_turn(
        arrays, np.arange(len(arrays.is_land)), 0, seen, turn,
        np.zeros(MAX_SOURCES, dtype=np.int32),
        np.zeros(32, dtype=np.int32),
        np.zeros(32, dtype=np.int32),
    )


MIRE = ("{T}, Pay 1 life, Sacrifice this land: Search your library for a Swamp or "
        "Mountain card, put it onto the battlefield, then shuffle.")
WILDS = make_card("Evolving Wilds", types=["Land"], text=FETCH)
SWAMP = make_card("Swamp", types=["Land"], colors=["B"])
FOREST = make_card("Forest", types=["Land"], colors=["G"])
UNDERGROUND_SEA = dict(
    make_card("Underground Sea", types=["Land"], text="({T}: Add {U} or {B}.)"),
    subtypes=["Island", "Swamp"],
)


def _fetch_hand(lands, targets, cost):
    # Draw only these lands and this spell. All fetch targets are still in the library.
    turn = len(lands)
    deck = [
        *lands, make_card("Spell", mana_cost=cost),
        make_card("Filler", count=39 - len(lands) - len(targets), mana_cost="{6}"),
        *targets,
    ]
    return _cast_with_fixed_order(deck, seen=6 + turn, turn=turn)


@pytest.mark.parametrize("second_land, targets", [
    (SWAMP, [FOREST]),
    (WILDS, [FOREST, SWAMP]),
], ids=["drawn", "two-fetches"])
def test_fetches_need_distinct_undrawn_targets(second_land, targets):
    lands = [WILDS, second_land, FOREST]
    assert _fetch_hand(lands, targets, "{1}{B}{B}") == (True, False)
    assert _fetch_hand(lands, targets + [SWAMP], "{1}{B}{B}") == (True, True)


def test_fetch_matches_subtypes_but_basic_search_excludes_typed_duals():
    island = make_card("Island", types=["Land"], colors=["U"])
    mire = make_card("Bloodstained Mire", types=["Land"], text=MIRE)
    family = make_card("Maestros Theater", types=["Land"], text=FAMILY)
    assert _fetch_hand([mire, island], [UNDERGROUND_SEA], "{U}{U}") == (True, True)
    for fetch in (family, WILDS):
        assert _fetch_hand([fetch, island], [UNDERGROUND_SEA], "{U}{U}") == (True, False)
    # A dual can make either color, but two fetches cannot both use that copy.
    assert _fetch_hand([mire, mire], [UNDERGROUND_SEA], "{U}{B}") == (True, False)
    assert _fetch_hand([mire, mire], [UNDERGROUND_SEA, SWAMP], "{U}{B}") == (True, True)


def test_exhausted_fetch_only_pays_generic_if_it_can_tap_for_mana():
    landscape = make_card("Landscape", types=["Land"], text="{T}: Add {C}.\n" + FETCH)
    assert _fetch_hand([WILDS, SWAMP], [], "{1}{B}") == (True, False)
    assert _fetch_hand([landscape, SWAMP], [], "{1}{B}") == (True, True)


def test_overlapping_fetches_reserve_the_only_target_of_a_restricted_search():
    family = make_card("Maestros Theater", types=["Land"], text=FAMILY)
    # The fetched lands enter tapped, so an untapped land is played last.
    wastes = make_card("Wastes", types=["Land"], text="{T}: Add {C}.")
    # Both can get the Swamp, but only Wilds can get the Forest.
    assert _fetch_hand(
        [WILDS, family, wastes], [SWAMP, FOREST], "{1}{B}{G}"
    ) == (True, True)
    # Even with three targets, neither Theater can fetch a Forest.
    assert _fetch_hand(
        [WILDS, family, family, wastes], [SWAMP, FOREST, FOREST], "{2}{B}{G}"
    ) == (True, False)


def test_fetches_keep_seeded_results_independent_of_input_order():
    deck = [
        WILDS, SWAMP, dict(FOREST, count=15),
        make_card("Murder", count=23, mana_cost="{1}{B}{B}"),
    ]
    stats = simulate_deck(deck, iterations=1000)
    assert stats["cast_t3"] == 0.0
    # Two black sources share a mask, but only the Swamp is a legal target.
    deck[2:3] = [
        make_card("Black land", types=["Land"], colors=["B"]),
        dict(FOREST, count=14),
    ]
    stats = simulate_deck(deck, iterations=1000)
    assert stats["cast_t3"] > 0.0
    assert stats == simulate_deck(deck[::-1], iterations=1000)


@pytest.mark.parametrize("forests, dorks", [(2, 2), (2, 1), (3, 2), (4, 2)])
def test_ramp_shares_previous_turn_budget_and_land_drop_cap(forests, dorks):
    forest = make_card("Forest", types=["Land"], colors=["G"])
    dork = make_card(
        "Ornithopter of Paradise", types=["Artifact", "Creature"], cmc=2,
        mana_cost="{2}", tags=["fixing_ramp"], text="{T}: Add one mana of any color.",
    )
    murder = make_card("Murder", cmc=3, types=["Instant"], mana_cost="{1}{B}{B}")
    filler = make_card("Filler", cmc=6, types=["Creature"], mana_cost="{6}")
    opening = [forest] * forests + [dork] * dorks + [murder]
    opening += [filler] * (7 - len(opening))
    # On the play: draw a filler on turn 2 and a Forest on turn 3.
    deck = opening + [filler, forest] + [filler] * 31

    assert _cast_with_fixed_order(deck, seen=9, turn=3) == (True, False)


def test_land_drop_cap_keeps_all_drawn_color_choices():
    deck = [
        make_card("Forest", count=3, types=["Land"], colors=["G"]),
        make_card("Island", count=2, types=["Land"], colors=["U"]),
        make_card("Blue Spell", cmc=2, mana_cost="{U}{U}", types=["Creature"]),
        make_card("Filler", count=34, cmc=6, mana_cost="{6}"),
    ]
    # Both Islands can be chosen even though Forests appear first in the hand.
    assert _cast_with_fixed_order(deck, seen=8, turn=2) == (True, True)


TAPPED = "This land enters tapped."


def _by_hand(lands, spell, turn):
    """
    Brute force: can `spell` (pip masks, generic) be cast on `turn`?
    `lands` is (first turn it can be played, color mask, tapped turns). Tries
    every order of playing one land a turn and every way of paying.
    """
    pips, generic = spell
    for plays in itertools.product([None, *range(len(lands))], repeat=turn):
        used = [i for i in plays if i is not None]
        if len(set(used)) < len(used):
            continue
        if any(i is not None and lands[i][0] > t for t, i in enumerate(plays, 1)):
            continue
        ready = [
            lands[i][1]
            for t, i in enumerate(plays, 1)
            if i is not None and (t < turn or not lands[i][2] & (1 << t))
        ]
        if len(ready) < len(pips) + generic:
            continue
        for sources in itertools.permutations(ready, len(pips)):
            if all(source & pip for source, pip in zip(sources, pips)):
                return True
    return False


def test_castability_matches_every_order_of_playing_lands():
    """The kernel agrees with a brute-force search on random hands."""
    rng = random.Random(1)
    kinds = [
        ("", 0),
        (TAPPED, 0b11110),
        ("This land enters tapped unless you control two or more other lands.", 0b00110),
        ("This land enters tapped unless you control two or fewer other lands.", 0b10000),
    ]
    filler = make_card("Filler", cmc=9, mana_cost="{9}")
    seen_results = set()
    for _ in range(1500):
        turn = rng.choice([2, 3, 4])
        seen = 6 + turn
        hand = [filler] * seen
        lands = []
        for spot in rng.sample(range(seen), rng.randint(turn - 1, turn + 2)):
            colors = rng.sample("WUB", rng.choice([1, 1, 2]))
            text, tapped = rng.choice(kinds)
            hand[spot] = make_card(
                "Land", types=["Land"], colors=colors,
                text=text + "\n{T}: Add " + " or ".join(f"{{{c}}}" for c in colors) + ".",
            )
            mask = sum({"W": W, "U": U, "B": B}[c] for c in colors)
            # 7 cards on turn 1, then one a turn
            lands.append((max(1, spot - 5), mask, tapped))
        empty = [i for i, c in enumerate(hand) if c is filler]
        pips = [rng.choice("WUB") for _ in range(rng.randint(0, turn))]
        generic = turn - len(pips)
        cost = (f"{{{generic}}}" if generic else "") + "".join(f"{{{p}}}" for p in pips)
        hand[rng.choice(empty)] = make_card("Spell", cmc=turn, mana_cost=cost)

        expected = _by_hand(
            lands, ([{"W": W, "U": U, "B": B}[p] for p in pips], generic), turn
        )
        deck = hand + [filler] * (40 - seen)
        assert _cast_with_fixed_order(deck, seen, turn) == (True, expected), (hand, turn)
        seen_results.add((turn, expected))
    assert len(seen_results) == 6  # castable and not, on every turn


# simulate_deck on main before tapped lands were counted (a54ebff)
UNTAPPED_STATS = {
    "mulligans": 11.7667, "screw_t3": 9.2667, "screw_t4": 24.5667,
    "flood_t5": 27.8, "cast_t2": 79.3667, "cast_t3": 66.1667, "cast_t4": 71.5667,
    "curve_out": 38.6667, "removal_t4": 0.0, "color_screw_t3": 13.0,
    "avg_hand_size": 6.855,
}


def test_without_tapped_lands_results_are_unchanged():
    """A deck with ramp, a filter and an untapped fetch keeps its numbers."""
    deck = [
        make_card("Swamp", count=8, types=["Land", "Basic"], colors=["B"]),
        make_card("Forest", count=7, types=["Land", "Basic"], colors=["G"]),
        make_card("Fetch", types=["Land"],
                  text=FETCH.replace("battlefield tapped", "battlefield")),
        make_card("Wastes", types=["Land"], text="{T}: Add {C}."),
        make_card("Rock", count=2, cmc=2, types=["Artifact"], mana_cost="{2}",
                  tags=["fixing_ramp"], text="{T}: Add one mana of any color."),
        make_card("Star", cmc=1, types=["Artifact"], mana_cost="{1}",
                  text="{1}, {T}, Sacrifice this artifact: Add one mana of any color."),
        make_card("Bear", count=6, cmc=2, mana_cost="{1}{G}"),
        make_card("Murder", count=7, cmc=3, mana_cost="{1}{B}{B}"),
        make_card("Mixed", count=7, cmc=4, mana_cost="{2}{B}{G}"),
    ]
    stats = simulate_deck(deck, iterations=3000)
    assert stats == pytest.approx(UNTAPPED_STATS, abs=1e-4)


def test_tapped_land_delays_a_spell_but_is_not_color_screw():
    swamp = make_card("Swamp", count=17, types=["Land"], colors=["B"])
    tapped = dict(swamp, name="Tapped Swamp", oracle_text=TAPPED + "\n{T}: Add {B}.")
    spells = make_card("Spell", count=23, cmc=3, mana_cost="{1}{B}{B}")

    untapped_stats = simulate_deck([swamp, spells], iterations=2000)
    tapped_stats = simulate_deck([tapped, spells], iterations=2000)

    assert untapped_stats["cast_t3"] > 50
    assert tapped_stats["cast_t3"] == 0  # the third land is always tapped
    assert tapped_stats["color_screw_t3"] == untapped_stats["color_screw_t3"] == 0
    assert tapped_stats["screw_t3"] == untapped_stats["screw_t3"]


def test_tapped_lands_hold_back_ramp():
    """A two-mana rock needs two lands in use on turn 2."""
    rock = make_card("Rock", cmc=2, types=["Artifact"], mana_cost="{2}",
                     tags=["fixing_ramp"], text="{T}: Add one mana of any color.")
    four = make_card("Four", cmc=4, mana_cost="{4}")
    filler = make_card("Filler", cmc=9, mana_cost="{9}")
    three = make_card("Three", cmc=3, mana_cost="{3}")

    def cast(second_land_text):
        first = make_card("Swamp", types=["Land"], colors=["B"])
        second = dict(first, oracle_text=second_land_text)
        # Two lands only: turn 3's three mana must include the rock
        hand = [first, second, rock, three, four, filler, filler, filler, filler]
        return _cast_with_fixed_order(hand + [filler] * 31, seen=9, turn=3)

    assert cast("") == (True, True)
    assert cast(TAPPED) == (True, True)  # played on turn 1, ready on turn 2
    both = make_card("Swamp", types=["Land"], colors=["B"], text=TAPPED)
    hand = [both, both, rock, three] + [filler] * 5
    assert _cast_with_fixed_order(hand + [filler] * 31, seen=9, turn=3) == (True, False)


def test_land_played_this_turn_can_feed_a_filter():
    prism = make_card("Star", cmc=1, types=["Artifact"], mana_cost="{1}",
                      text="{1}, {T}, Sacrifice this artifact: Add one mana of any color.")
    island = make_card("Island", types=["Land"], colors=["U"])
    forest = make_card("Forest", types=["Land"], colors=["G"])
    spell = make_card("Blue Spell", cmc=2, mana_cost="{U}{U}")
    filler = make_card("Filler", cmc=9, mana_cost="{9}")

    def cast(drawn):
        hand = [island, prism, spell] + [filler] * 4 + [drawn]
        return _cast_with_fixed_order(hand + [filler] * 32, seen=8, turn=2)

    assert cast(forest) == (True, True)
    assert cast(dict(forest, oracle_text=TAPPED)) == (True, False)
    assert cast(filler) == (True, False)


def test_fetched_land_enters_tapped():
    # Wilds then a Swamp: the basic Wilds finds on turn 1 is ready on turn 2.
    assert _fetch_hand([WILDS, SWAMP], [SWAMP], "{B}{B}") == (True, True)
    # Two Wilds: whichever is played on turn 2 brings its land in tapped.
    assert _fetch_hand([WILDS, WILDS], [SWAMP, SWAMP], "{B}{B}") == (True, False)
    # A fetch whose land arrives untapped pays the turn it is played.
    mire = make_card("Bloodstained Mire", types=["Land"], text=MIRE)
    assert _fetch_hand([WILDS, mire], [SWAMP, SWAMP], "{B}{B}") == (True, True)
    assert _fetch_hand([WILDS, mire], [SWAMP], "{B}{B}") == (True, False)


@pytest.mark.parametrize("text, turns", [
    ("", 0),
    ("{T}: Add {R} or {G}.", 0),
    (TAPPED, 0b11110),
    ("This land enters the battlefield tapped.", 0b11110),
    ("This land enters tapped unless a player has 13 or less life.", 0b11110),
    ("This land enters tapped unless you control a basic land.", 0),
    ("This land enters tapped unless you control an Island or a Swamp.", 0),
    ("This land enters tapped unless you control two or more other lands.", 0b00110),
    ("This land enters tapped unless you control two or fewer other lands.", 0b10000),
    ("As this land enters, you may pay 2 life. If you don't, it enters tapped.", 0),
    (FETCH, 0b11110),
    (FAMILY, 0b11110),
    (FETCH + " Then if you control four or more lands, untap that land.", 0b01110),
    (FETCH.replace("battlefield tapped", "battlefield"), 0),
    (MIRE, 0),
    (("{T}: Add {C}.\n{1}, {T}, Sacrifice this land: Search your library for a basic "
      "land card, put it onto the battlefield tapped, then shuffle."), 0),
])
def test_turns_on_which_a_land_enters_tapped(text, turns):
    deck = [
        make_card("Test Land", types=["Land"], text=text),
        make_card("Filler", count=39, cmc=6, mana_cost="{6}"),
    ]
    assert _parse_deck_to_arrays(deck).enters_tapped[0] == turns


def test_simulator_invalid_deck_size():
    """Verify the simulator immediately rejects decks with fewer than 40 cards."""
    # Create a 39 card deck
    deck = [make_card("Mountain", count=39, types=["Land"])]

    # Should safely return None instead of throwing index bounds errors in NumPy
    result = simulate_deck(deck)
    assert result is None


def test_simulator_uses_every_card_of_a_larger_deck():
    """A 45-card deck is simulated whole, so list order can't hide cards."""
    spells = make_card("Bear", count=28, cmc=2, mana_cost="{1}{G}",
                       types=["Creature"], colors=["G"])
    forests = make_card("Forest", count=17, types=["Land"], colors=["G"])

    lands_last = simulate_deck([spells, forests], iterations=4000)
    lands_first = simulate_deck([forests, spells], iterations=4000)
    first_forty = simulate_deck(
        [spells, dict(forests, count=12)], iterations=4000
    )

    assert lands_last == lands_first
    # 17 of 45 is 37.8% lands, far more than the 30% of the first 40 cards.
    assert lands_last["screw_t3"] < first_forty["screw_t3"] - 5


def test_parsing_bitmasks_and_flags():
    """Verify that Python dictionaries are correctly translated to Numba-safe NumPy bitmasks."""
    deck = [
        # 1. Standard Land (Red = 8)
        make_card("Mountain", count=1, types=["Land"], colors=["R"]),
        # 2. Dual Land (Blue/Black = 2 | 4 = 6)
        make_card("Watery Grave", count=1, types=["Land"], colors=["U", "B"]),
        # 3. Any Color Land (WUBRG = 31)
        make_card(
            "Unknown Shores", count=1, types=["Land"], text="add one mana of any color"
        ),
        # 4. Ramp Artifact (Any Color)
        make_card(
            "Manalith", count=1, types=["Artifact"], tags=["fixing_ramp"],
            text="{T}: Add one mana of any color.",
        ),
        # 5. Removal Spell
        make_card(
            "Murder",
            count=1,
            cmc=3,
            types=["Instant"],
            mana_cost="{1}{B}{B}",
            tags=["removal"],
        ),
        # 6. Hybrid Mana Spell (each pip accepts either color -> U|R = 2|8 = 10)
        make_card(
            "Hybrid Spell", count=1, cmc=2, types=["Sorcery"], mana_cost="{U/R}{U/R}"
        ),
    ]
    # Pad to 40 to pass the size check
    deck.append(make_card("Filler", count=34, types=["Creature"]))

    arrays = _parse_deck_to_arrays(deck)
    assert arrays is not None

    # Verify Booleans
    assert arrays.is_land[0]  # Mountain
    assert not arrays.is_land[3]  # Manalith is an artifact
    assert arrays.is_ramp[3]  # Manalith is ramp
    assert arrays.is_removal[4]  # Murder

    # Verify Mana Produced Bitmasks
    assert arrays.mana_produced[0] == 8  # Red
    assert arrays.mana_produced[1] == 6  # Blue (2) | Black (4)
    assert arrays.mana_produced[2] == 31  # Any color -> 1|2|4|8|16 = 31
    assert arrays.mana_produced[3] == 31  # Ramp any color -> 31

    # Verify pip requirements: one entry per colored pip, plus generic count
    # Murder {1}{B}{B}: two separate Black (4) pips and one generic
    assert arrays.pip_count[4] == 2
    assert list(arrays.pips[4, :2]) == [4, 4]
    assert arrays.generic[4] == 1
    assert arrays.costs[4] == 3
    # Hybrid Spell keeps BOTH options of each '{U/R}' pip: U (2) | R (8) = 10
    assert arrays.pip_count[5] == 2
    assert list(arrays.pips[5, :2]) == [10, 10]
    assert arrays.generic[5] == 0
    # Fixed-width layout for the numba kernel
    assert arrays.pips.shape == (40, MAX_PIPS)


@pytest.mark.parametrize(
    "cost,cmc,expected",
    [
        ("{1}{B}{B}", 3, ([4, 4], 1)),
        ("{G/U}", 1, ([18], 0)),
        ("{G/P}", 1, ([16], 0)),
        ("{2/W}{2/W}", 4, ([], 4)),
        ("{X}{R}{R}", 2, ([8, 8], 0)),
        ("{C}{C}", 2, ([], 2)),
        ("{10}", 10, ([], 10)),
        ("{1}{R} // {3}{U}{U}", 7, ([8], 1)),
        ("", 3, ([], 3)),
        (None, 0, ([], 0)),
    ],
)
def test_parse_mana_cost(cost, cmc, expected):
    """Printed costs become a list of colored pip masks plus a generic count."""
    assert parse_mana_cost(cost, cmc) == expected


def test_mulligan_0_lands():
    """A deck with 0 lands should trigger a mulligan 100% of the time."""
    deck = [make_card("Goblin", count=40, cmc=1, types=["Creature"], mana_cost="{R}")]

    # Numba JIT compiling happens here; it will run very fast
    stats = simulate_deck(deck, iterations=1000)

    assert stats["mulligans"] == 100.0
    assert stats["screw_t3"] == 100.0  # Can't play 3 lands by turn 3
    assert stats["cast_t2"] == 0.0


def test_mulligan_40_lands():
    """A deck with 40 lands should also trigger a mulligan 100% of the time (Flood protection)."""
    deck = [make_card("Mountain", count=40, types=["Land"], colors=["R"])]

    stats = simulate_deck(deck, iterations=1000)

    assert stats["mulligans"] == 100.0
    assert stats["flood_t5"] == 100.0  # Will definitely have >= 6 lands by turn 5
    assert stats["screw_t3"] == 0.0
    assert stats["cast_t2"] == 0.0


def test_perfect_mono_red_aggro():
    """A perfectly balanced mono-color deck should have 0% color screw and high cast rates."""
    deck = [
        make_card("Mountain", count=17, types=["Land"], colors=["R"]),
        make_card(
            "Red 2-Drop", count=15, cmc=2, types=["Creature"], mana_cost="{1}{R}"
        ),
        make_card("Red 3-Drop", count=8, cmc=3, types=["Creature"], mana_cost="{2}{R}"),
    ]

    stats = simulate_deck(deck, iterations=2000)

    # With 17 lands and mono-red, color screw on Turn 3 should be mathematically impossible
    assert stats["color_screw_t3"] == 0.0

    # Cast rates should be extremely healthy
    assert stats["cast_t2"] > 50.0
    assert stats["cast_t3"] > 50.0


def test_uncastable_deck_color_screw():
    """A deck with lands that don't match the spells should flag massive color screw."""
    deck = [
        make_card("Forest", count=17, types=["Land"], colors=["G"]),
        make_card(
            "Blue 3-Drop", count=23, cmc=3, types=["Creature"], mana_cost="{1}{U}{U}"
        ),
    ]

    stats = simulate_deck(deck, iterations=2000)

    # We have zero blue sources. We can NEVER cast our spells.
    assert stats["cast_t3"] == 0.0

    # Color screw triggers when you have enough total lands (3), a 3-drop in hand, but lack the right colors
    assert stats["color_screw_t3"] > 50.0


def test_any_color_ramp_fixing():
    """Verify that 'Any Color' lands and ramp artifacts satisfy strict color requirements."""
    deck = [
        # Only 5 actual blue sources
        make_card("Island", count=5, types=["Land"], colors=["U"]),
        # 12 "Any Color" sources
        make_card(
            "Unknown Shores", count=12, types=["Land"], text="add one mana of any color"
        ),
        # Spells demanding intense blue
        make_card(
            "Archmage Charm", count=23, cmc=3, types=["Instant"], mana_cost="{U}{U}{U}"
        ),
    ]

    stats = simulate_deck(deck, iterations=2000)

    # Even though we only have 5 islands, the 'Unknown Shores' provides bitmask 31 (WUBRG).
    # This should allow us to cast UUU semi-regularly, preventing 100% color screw.
    assert stats["cast_t3"] > 10.0
    # It won't be perfect, but it definitely shouldn't be 0
    assert stats["color_screw_t3"] < 100.0


def test_removal_tracking():
    """Verify the simulator correctly tracks if we hold interaction by Turn 4."""
    deck = [
        make_card("Swamp", count=17, types=["Land"], colors=["B"]),
        make_card("Murder", count=23, cmc=3, types=["Instant"], tags=["removal"]),
    ]

    stats = simulate_deck(deck, iterations=1000)

    # If 23 of our cards are removal, the odds of seeing one by turn 4 are ~100%
    assert stats["removal_t4"] > 95.0


# --- REGRESSION TESTS: issue #203 (castability used bitmask OR of colors) ---


def test_single_source_cannot_pay_double_pip():
    """One Swamp must not satisfy {B}{B}: each pip needs its own source."""
    deck = [
        make_card("Swamp", count=1, types=["Land"], colors=["B"]),
        make_card("Island", count=16, types=["Land"], colors=["U"]),
        make_card("Murder", count=23, cmc=3, types=["Instant"], mana_cost="{1}{B}{B}"),
    ]

    stats = simulate_deck(deck, iterations=1000)

    assert stats["cast_t3"] == 0.0


def test_two_sources_can_pay_double_pip():
    """With plenty of Black sources {1}{B}{B} must be castable on turn 3."""
    deck = [
        make_card("Swamp", count=9, types=["Land"], colors=["B"]),
        make_card("Island", count=8, types=["Land"], colors=["U"]),
        make_card("Murder", count=23, cmc=3, types=["Instant"], mana_cost="{1}{B}{B}"),
    ]

    stats = simulate_deck(deck, iterations=2000)

    assert stats["cast_t3"] > 30.0


def test_dual_land_is_a_single_source():
    """A U/B dual can pay one pip, not two: {B}{B} with only the dual making B
    is never castable, while {U}{B} (dual for B, Island for U) is."""
    lands = [
        make_card("Watery Grave", count=1, types=["Land"], colors=["U", "B"]),
        make_card("Island", count=16, types=["Land"], colors=["U"]),
    ]
    double_black = lands + [
        make_card("Pip Hog", count=23, cmc=2, types=["Creature"], mana_cost="{B}{B}")
    ]
    gold = lands + [
        make_card("Dimir Bear", count=23, cmc=2, types=["Creature"], mana_cost="{U}{B}")
    ]

    assert simulate_deck(double_black, iterations=1000)["cast_t2"] == 0.0
    assert simulate_deck(gold, iterations=2000)["cast_t2"] > 0.0


def test_hybrid_pip_accepts_either_color():
    """{G/U} must be payable with an Island (previously only G was accepted)."""
    deck = [
        make_card("Island", count=17, types=["Land"], colors=["U"]),
        make_card(
            "Hybrid Bear", count=23, cmc=2, types=["Creature"], mana_cost="{1}{G/U}"
        ),
    ]

    stats = simulate_deck(deck, iterations=2000)

    assert stats["cast_t2"] > 50.0


def test_uncastable_fixer_does_not_provide_mana():
    """A mana rock only fixes if it could actually be cast. {R}{R} rocks in a
    deck of Islands never resolve, so the red 2-drops are never castable."""
    deck = [
        make_card("Island", count=17, types=["Land"], colors=["U"]),
        make_card(
            "Red Rock",
            count=3,
            cmc=2,
            types=["Artifact"],
            mana_cost="{R}{R}",
            text="{T}: Add one mana of any color.",
        ),
        make_card("Red Bear", count=20, cmc=2, types=["Creature"], mana_cost="{1}{R}"),
    ]

    stats = simulate_deck(deck, iterations=1000)

    assert stats["cast_t2"] == 0.0


def _rock_deck(rock_cost, rock_cmc, spell_cost, spell_cmc):
    return [
        make_card("Island", count=17, types=["Land"], colors=["U"]),
        make_card(
            "Mind Stone",
            count=3,
            cmc=rock_cmc,
            types=["Artifact"],
            mana_cost=rock_cost,
            text="{T}: Add one mana of any color.",
        ),
        # Red spells: only castable with the rock's mana
        make_card(
            "Red Spell",
            count=20,
            cmc=spell_cmc,
            types=["Creature"],
            mana_cost=spell_cost,
        ),
    ]


def test_expensive_ramp_does_not_fix_early_turns():
    """A 3-mana rock can't be cast before turn 3, so it can't supply red for a
    turn-2 play (previously ramp of any mana value counted on turn 2)."""
    stats = simulate_deck(_rock_deck("{3}", 3, "{1}{R}", 2), iterations=1000)

    assert stats["cast_t2"] == 0.0


def test_castable_ramp_fixes_later_turns():
    """A 2-mana rock cast on turn 2 supplies red for the turn-3 play."""
    stats = simulate_deck(_rock_deck("{2}", 2, "{2}{R}", 3), iterations=2000)

    assert stats["cast_t3"] > 20.0


def test_castability_uses_printed_cost_not_landcycling():
    """A {5}{U} landcycler is a 6-drop for castability, not a 2-drop."""
    deck = [
        make_card("Island", count=17, types=["Land"], colors=["U"]),
        make_card(
            "Big Cycler",
            count=23,
            cmc=6,
            types=["Creature"],
            mana_cost="{5}{U}",
            text="Islandcycling {2}",
        ),
    ]

    stats = simulate_deck(deck, iterations=1000)

    assert stats["cast_t2"] == 0.0
    assert stats["cast_t3"] == 0.0
    assert stats["cast_t4"] == 0.0
