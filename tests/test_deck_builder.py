"""
tests/test_deck_builder.py
High-impact test targeting the V4 Deck Suggester and Holistic Scoring engine.
"""

import pytest
from unittest.mock import MagicMock
from src.card_logic import suggest_deck, calculate_dynamic_mana_base, count_fixing
from src.configuration import Configuration


@pytest.fixture
def mock_metrics():
    metrics = MagicMock()
    # Mocking the global average to 55.0% and Standard Deviation to 3.0
    metrics.get_metrics.return_value = (55.0, 3.0)
    return metrics


@pytest.fixture
def sample_pool():
    pool = []
    # 1. Add 15 solid On-Color (Green/Red) Spells
    for i in range(15):
        pool.append(
            {
                "name": f"Gruul Beater {i}",
                "types": ["Creature"],
                "colors": ["R", "G"],
                "cmc": 4,
                "mana_cost": "{2}{R}{G}",
                "deck_colors": {"All Decks": {"gihwr": 59.0}},
            }
        )
    # 2. Add 1 Off-Color Elite Bomb (Blue) for the Splash builder to find
    pool.append(
        {
            "name": "Dream Trawler",
            "types": ["Creature"],
            "colors": ["U"],
            "cmc": 6,
            "mana_cost": "{4}{U}{U}",
            "deck_colors": {"All Decks": {"gihwr": 65.0}},  # Very high win rate
        }
    )
    # 3. Add 15 low-CMC Aggro cards
    for i in range(15):
        pool.append(
            {
                "name": f"Goblin {i}",
                "types": ["Creature"],
                "colors": ["R"],
                "cmc": 1,
                "mana_cost": "{R}",
                "deck_colors": {"All Decks": {"gihwr": 56.0}},
            }
        )
    # 4. Add Fixing to satisfy the Alien Gold/Splash protection
    for i in range(3):
        pool.append(
            {
                "name": f"Evolving Wilds {i}",
                "types": ["Land"],
                "colors": [],
                "text": "search your library for a basic land",
                "deck_colors": {"All Decks": {"gihwr": 55.0}},
            }
        )
    return pool


def test_full_deck_suggestion_pipeline(sample_pool, mock_metrics):
    """
    Passes a simulated draft pool into the engine to trigger the creation of
    Consistency and Greedy deck variants.
    """
    config = Configuration()
    # Three splashable cards: a deck that differs by fewer isn't shown. The bomb
    # asks for two blue symbols in this pool, and such cards are never splashed.
    bomb = next(c for c in sample_pool if c["name"] == "Dream Trawler")
    bomb["mana_cost"] = "{5}{U}"
    sample_pool += [{**bomb, "name": f"Air Elemental {i}"} for i in range(2)]

    # Run the massive function
    results = suggest_deck(sample_pool, mock_metrics, config, event_type="PremierDraft")

    # Assertions
    assert len(results) > 0, "Deck builder failed to generate any archetypes."

    labels = list(results.keys())

    # Ensure it generated different variants
    assert any("Safe Core" in label for label in labels) or any(
        "Consistent" in label for label in labels
    ), "Failed to build Safe Core/Consistency variant"

    assert not any(
        "Tempo" in label for label in labels
    ), "The Tempo variant is no longer suggested"

    assert any("Splash" in label for label in labels), "Failed to build Splash variant"


def test_deck_score_ignores_simulated_mana_rates(sample_pool, mock_metrics, monkeypatch):
    """The simulator's rates are shown with a deck but don't change its score."""
    from src.advisor import deck_builder

    def ratings(rate):
        stats = dict.fromkeys(
            ("cast_t2", "cast_t3", "cast_t4", "curve_out", "screw_t3",
             "color_screw_t3", "flood_t5"),
            rate,
        )
        monkeypatch.setattr(deck_builder, "simulate_deck", lambda *a, **kw: stats)
        deck_builder.clear_deck_cache()
        decks = suggest_deck(sample_pool, mock_metrics, Configuration())
        assert all(d["stats"] == stats for d in decks.values())
        return [(d["rating"], d["breakdown"]) for d in decks.values()]

    try:
        calm, awful = ratings(0.0), ratings(90.0)
    finally:
        deck_builder.clear_deck_cache()
    assert calm and calm == awful


def test_safe_core_is_labeled_but_not_moved_to_first(sample_pool, mock_metrics, monkeypatch):
    """Suggest Deck shows its decks in score order: the Safe Core deck keeps its
    label and place even when it rates close to a better three-color deck."""
    from src.advisor import deck_builder

    def score(deck, colors, pool_size, metrics, splash=(), tier_data=None):
        # Gruul splashing the blue bomb (three identity colors) rates highest;
        # the Gruul deck without it trails by 3 points, inside the old
        # 6-point allowance; the rest trail far behind.
        names = {c["name"] for c in deck}
        gruul = any(n.startswith("Gruul Beater") for n in names)
        if gruul:
            return (80.0 if "Dream Trawler" in names else 77.0), ""
        return 60.0, ""

    monkeypatch.setattr(deck_builder, "score_build", score)
    deck_builder.clear_deck_cache()
    try:
        decks = suggest_deck(sample_pool, mock_metrics, Configuration())
    finally:
        deck_builder.clear_deck_cache()
    labels, ratings = list(decks), [d["rating"] for d in decks.values()]
    assert ratings == sorted(ratings, reverse=True)
    assert "Safe Core" not in labels[0]
    assert any("Safe Core" in label for label in labels[1:])


def test_dynamic_mana_base_math():
    """Verify the proportional land allocation guarantees minimums."""
    # Simulate a deck heavily skewed to Red, with a light Green splash
    spells = [{"mana_cost": "{R}"} for _ in range(15)] + [
        {"mana_cost": "{G}"} for _ in range(2)
    ]

    lands = calculate_dynamic_mana_base(spells, [], ["R", "G"], forced_count=17)

    # Count the generated basic lands
    forests = sum(1 for c in lands if c["name"] == "Forest")
    mountains = sum(1 for c in lands if c["name"] == "Mountain")

    assert len(lands) == 17
    assert forests >= 3, "Light splash should have a hard floor of 3 sources"
    assert mountains >= 6, "Primary color should have a hard floor of 6 sources"


def test_hybrid_mana_does_not_force_unneeded_lands():
    spells = [{"mana_cost": "{U}"} for _ in range(15)] + [
        {"mana_cost": "{W/U}"} for _ in range(2)
    ]
    lands = calculate_dynamic_mana_base(spells, [], ["U", "W"], forced_count=17)

    plains = sum(1 for c in lands if c["name"] == "Plains")
    islands = sum(1 for c in lands if c["name"] == "Island")

    assert plains == 0
    assert islands == 17


def test_proportional_mana_base_fixes_starvation():
    """Verify that a 3-color pool distributes lands using Frank Karsten targets and caps splash basics."""
    spells = (
        [{"mana_cost": "{U}"} for _ in range(8)]
        + [{"mana_cost": "{B}"} for _ in range(3)]
        + [{"mana_cost": "{G}"} for _ in range(7)]
    )

    lands = calculate_dynamic_mana_base(spells, [], ["U", "B", "G"], forced_count=17)

    islands = sum(1 for c in lands if c["name"] == "Island")
    swamps = sum(1 for c in lands if c["name"] == "Swamp")
    forests = sum(1 for c in lands if c["name"] == "Forest")

    assert islands == 8
    assert swamps == 2
    assert forests == 7


def test_mana_source_analyzer():
    """Verify the fixing counter correctly identifies fetch lands and duals."""
    pool = [
        {"name": "Forest", "types": ["Land", "Basic"]},  # Should be ignored
        {"name": "Jungle Hollow", "types": ["Land"], "colors": ["B", "G"]},  # Dual
        {
            "name": "Unknown Shores",
            "types": ["Land"],
            "text": "add one mana of any color",
        },  # Any
    ]

    fixing = count_fixing(pool)

    assert fixing["G"] == 2
    assert fixing["B"] == 2
    assert fixing["R"] == 1


def _variant(label, rating, colors, breakdown="", identity_colors=None):
    return (
        label,
        {
            "rating": rating,
            "colors": colors,
            "identity_colors": (
                identity_colors if identity_colors is not None else colors
            ),
            "breakdown": breakdown,
            "deck_cards": [],
        },
    )


def test_safe_deck_prefers_best_two_color():
    from src.advisor.deck_builder import select_safe_deck_index

    final_list = [
        _variant("BG Good Stuff", 83.0, ["G", "B", "U", "W", "R"]),
        _variant("UG Consistent", 65.0, ["G", "U"], breakdown="Solid"),
    ]
    assert select_safe_deck_index(final_list) == 1


def test_safe_deck_uses_identity_colors_ignoring_incidental_splash():
    """A deck labeled 3-color only because one gold card adds a single off-color
    pip (identity_colors == 2) still counts as the safe 2-color option."""
    from src.advisor.deck_builder import select_safe_deck_index

    final_list = [
        _variant(
            "BG Good Stuff",
            83.0,
            ["G", "B", "U", "W", "R"],
            identity_colors=["G", "B", "U"],
        ),
        _variant(
            "BG Splash W",
            79.0,
            ["G", "B", "W"],
            breakdown="Solid",
            identity_colors=["G", "B"],
        ),
    ]
    assert select_safe_deck_index(final_list) == 1


def test_safe_deck_prefers_complete_over_incomplete():
    """A complete 2-color deck beats a higher-rated but incomplete one."""
    from src.advisor.deck_builder import select_safe_deck_index

    final_list = [
        _variant("Soup", 83.0, ["G", "B", "U"]),
        _variant(
            "GU Incomplete", 50.0, ["G", "U"], breakdown="Incomplete Deck (-20.0)"
        ),
        _variant("GB Complete", 45.0, ["G", "B"], breakdown="Solid"),
    ]
    assert select_safe_deck_index(final_list) == 2


def test_safe_deck_surfaces_incomplete_two_color_when_only_option():
    """User always wants at least one <=2-color deck: an incomplete, weak, or
    far-behind 2-color deck is still surfaced when it's the only non-soupy option."""
    from src.advisor.deck_builder import select_safe_deck_index

    final_list = [
        _variant("BG Good Stuff", 83.0, ["G", "B", "U", "W", "R"]),
        _variant("UG Splash W", 82.0, ["G", "U", "W"]),
        _variant(
            "G Splash W",
            14.0,
            ["G", "W"],
            breakdown="Incomplete Deck (-20.0)",
            identity_colors=["G"],
        ),
    ]
    assert select_safe_deck_index(final_list) == 2


def test_safe_deck_tiebreak_prefers_tighter_mana():
    """Two near-equal 2-color-identity decks: prefer the one with fewer actual
    colors (fewer incidental splashes) so 'Safe' has the tightest mana."""
    from src.advisor.deck_builder import select_safe_deck_index

    final_list = [
        _variant(
            "BG Splash WU",
            82.0,
            ["G", "B", "W", "U"],
            breakdown="Solid",
            identity_colors=["G", "B"],
        ),
        _variant(
            "UG Splash W",
            82.0,
            ["G", "U", "W"],
            breakdown="Solid",
            identity_colors=["G", "U"],
        ),
    ]
    # Same rounded rating; UG has fewer displayed colors -> tighter -> chosen.
    assert select_safe_deck_index(final_list) == 1


def test_safe_deck_none_when_all_soupy():
    """Only returns -1 when the pool genuinely can't form any <=2-color deck."""
    from src.advisor.deck_builder import select_safe_deck_index

    final_list = [
        _variant("Soup A", 83.0, ["G", "B", "U"]),
        _variant("Soup B", 80.0, ["W", "U", "R"]),
    ]
    assert select_safe_deck_index(final_list) == -1


def _greedy_pool(main_g, main_b, splash_u):
    """Pool with castable GB main spells, strong mono-U splash candidates, and
    one GU dual so the splash is mechanically enabled."""
    pool = [
        {
            "name": f"G Bear {i}",
            "types": ["Creature"],
            "colors": ["G"],
            "cmc": 2,
            "mana_cost": "{1}{G}",
            "deck_colors": {"All Decks": {"gihwr": 56.0}},
        }
        for i in range(main_g)
    ]
    pool += [
        {
            "name": f"B Bruiser {i}",
            "types": ["Creature"],
            "colors": ["B"],
            "cmc": 3,
            "mana_cost": "{2}{B}",
            "deck_colors": {"All Decks": {"gihwr": 56.0}},
        }
        for i in range(main_b)
    ]
    pool += [
        {
            "name": f"U Bomb {i}",
            "types": ["Creature"],
            "colors": ["U"],
            "cmc": 3,
            "mana_cost": "{2}{U}",
            "deck_colors": {"All Decks": {"gihwr": 62.0}},
        }
        for i in range(splash_u)
    ]
    pool.append(
        {
            "name": "GU Dual",
            "types": ["Land"],
            "colors": ["G", "U"],
            "deck_colors": {"All Decks": {"gihwr": 54.0}},
        }
    )
    return pool


def test_soup_takes_the_best_rated_spells_fixers_or_not(mock_metrics):
    """A fixer used to get 5 points extra in this build."""
    from src.card_logic import build_variant_soup

    def spell(name, rate, text=""):
        return {"name": name, "types": ["Creature"], "colors": ["G"], "cmc": 2, "mana_cost": "{1}{G}",
                "text": text, "deck_colors": {"All Decks": {"gihwr": rate}}}

    pool = [spell(f"Bear {i}", 56.0) for i in range(23)] + [spell("Fixer", 52.0, "Add one mana of any color.")]
    deck, _ = build_variant_soup(pool, mock_metrics)
    names = {c["name"] for c in deck}
    assert "Fixer" not in names and "Bear 22" in names


def test_greedy_splash_is_capped(mock_metrics):
    """Regression: with thin main colors the greedy builder filled the deck
    with every splash candidate (6 'splash' cards on 2 sources)."""
    from src.card_logic import build_variant_greedy

    pool = _greedy_pool(main_g=9, main_b=9, splash_u=6)
    deck, splash_col = build_variant_greedy(pool, ["B", "G"], mock_metrics)

    assert deck is not None
    assert splash_col == "U"
    u_spells = sum(
        c.get("count", 1)
        for c in deck
        if c.get("colors") == ["U"] and "Land" not in c.get("types", [])
    )
    assert u_spells == 3, f"Splash not capped: {u_spells} blue spells"


def _blue_spells(deck):
    return sum(c["count"] for c in deck if c["colors"] == ["U"] and "Land" not in c["types"])


def test_splash_cards_must_rate_above_the_pairs_own(mock_metrics):
    """With enough playables in the pair, a splash card used to replace the 23rd
    spell whatever its rating, and only one did."""
    from src.card_logic import build_variant_greedy

    pool = _greedy_pool(main_g=13, main_b=13, splash_u=6)  # blue 62%, the rest 56%
    deck, color = build_variant_greedy(pool, ["B", "G"], mock_metrics)
    assert color == "U" and _blue_spells(deck) == 3

    for card in pool:
        if card["colors"] == ["U"]:
            card["deck_colors"]["All Decks"]["gihwr"] = 55.0
    assert build_variant_greedy(pool, ["B", "G"], mock_metrics) == (None, "")


def test_a_thin_pair_is_not_filled_with_splash_cards(mock_metrics):
    """14 playables and 3 splash cards: the deck stays short, and its score says so."""
    from src.advisor.deck_builder import score_build
    from src.card_logic import build_variant_greedy

    pool = _greedy_pool(main_g=7, main_b=7, splash_u=6)
    deck, color = build_variant_greedy(pool, ["B", "G"], mock_metrics)
    assert color == "U" and _blue_spells(deck) == 3
    score, notes = score_build(deck, ["B", "G", "U"], 42, mock_metrics, splash=["U"])
    assert "Incomplete Deck" in notes and score < 75.0


def test_decks_with_the_same_label_are_all_kept(sample_pool, mock_metrics, monkeypatch):
    """Labels round the score, so two different decks can read the same. Neither
    may replace the other, in the result or in the window's running updates."""
    from src.advisor import deck_builder

    def deck(name):
        spells = [
            {"name": f"{name} {i}", "types": ["Creature"], "colors": ["R", "G"],
             "cmc": 2, "mana_cost": "{R}{G}"}
            for i in range(23)
        ]
        return spells + [{"name": "Mountain", "types": ["Basic", "Land"], "count": 17}]

    scores = {"Best": 84.0, "First": 79.7, "Second": 80.3}
    decks = iter([deck(name) for name in scores])
    monkeypatch.setattr(deck_builder, "identify_top_pairs", lambda *a: [["R", "G"]] * 3)
    monkeypatch.setattr(deck_builder, "build_variant_consistency", lambda *a: next(decks))
    monkeypatch.setattr(deck_builder, "build_variant_greedy", lambda *a: (None, ""))
    monkeypatch.setattr(deck_builder, "build_variant_soup", lambda *a: (None, []))
    monkeypatch.setattr(deck_builder, "simulate_deck", lambda *a, **kw: {})
    monkeypatch.setattr(deck_builder, "estimate_record", lambda *a: "5-3")
    monkeypatch.setattr(
        deck_builder, "score_build",
        lambda d, *a, **kw: (scores[d[0]["name"].rsplit(" ", 1)[0]], ""),
    )
    updates = []
    deck_builder.clear_deck_cache()
    try:
        results = suggest_deck(
            sample_pool, mock_metrics, Configuration(),
            progress_callback=lambda m: updates.append(m.get("variant_label")),
        )
    finally:
        deck_builder.clear_deck_cache()

    ratings = [d["rating"] for label, d in results.items() if "16 Lands" not in label]
    assert ratings == [84.0, 80.3, 79.7]
    labels = [label for label in updates if label]
    assert len(labels) == len(set(labels)) == 3
    assert labels[1] == "RG Consistent [Est: 5-3] (Power: 80)"
    assert labels[2] == labels[1] + " #2"


def _count(cards, land):
    return sum(c["count"] for c in cards if ("Land" in c["types"]) == land)


def _names(cards):
    return {c["name"]: c["count"] for c in cards if "Basic" not in c["types"]}


def _shown(monkeypatch, pool, metrics, powers, safe=None, sixteen=True):
    """Suggest Deck's [label, Power] when its builders make decks of these Powers, no
    two alike. All have three colors, except the one at safe."""
    from src.advisor import deck_builder

    def deck(i):
        colors = ["R", "G"] if i == safe else ["R", "G", "W"]
        return [{"name": f"Deck {i} card {k}", "types": ["Creature"], "colors": [colors[k % len(colors)]],
                 "cmc": 2, "mana_cost": "{1}{%s}" % colors[k % len(colors)]} for k in range(23)
                ] + [{"name": "Mountain", "types": ["Basic", "Land"], "count": 17}]

    decks = iter([deck(i) for i in range(len(powers))])
    monkeypatch.setattr(deck_builder, "identify_top_pairs", lambda *a: [["R", "G"]] * len(powers))
    monkeypatch.setattr(deck_builder, "build_variant_consistency", lambda *a: next(decks))
    monkeypatch.setattr(deck_builder, "build_variant_greedy", lambda *a: (None, ""))
    monkeypatch.setattr(deck_builder, "build_variant_soup", lambda *a: (None, []))
    monkeypatch.setattr(deck_builder, "simulate_deck", lambda *a, **kw: {})
    monkeypatch.setattr(deck_builder, "score_build", lambda d, *a, **kw: (powers[int(d[0]["name"].split()[1])], ""))
    if not sixteen:
        monkeypatch.setattr(deck_builder, "sixteen_land_version", lambda *a: None)
    else:
        monkeypatch.setattr(deck_builder, "sixteen_land_version", lambda data, metrics: data["deck_cards"])
    deck_builder.clear_deck_cache()
    try:
        return [(label, d["rating"]) for label, d in suggest_deck(pool, metrics, Configuration()).items()]
    finally:
        deck_builder.clear_deck_cache()


def test_at_most_five_decks_with_the_16_land_one(sample_pool, mock_metrics, monkeypatch):
    powers = [80.0, 79.5, 79.0, 78.5, 78.0, 77.5, 77.0]
    shown = _shown(monkeypatch, sample_pool, mock_metrics, powers)
    assert [p for _, p in shown] == [80.0, 80.0, 79.5, 79.0, 78.5] and "16 Lands" in shown[1][0]
    shown = _shown(monkeypatch, sample_pool, mock_metrics, powers, sixteen=False)
    assert [p for _, p in shown] == powers[:5]


def test_a_deck_far_behind_the_first_is_not_shown(sample_pool, mock_metrics, monkeypatch):
    shown = _shown(monkeypatch, sample_pool, mock_metrics, [80.0, 75.0, 74.9], sixteen=False)
    assert [p for _, p in shown] == [80.0, 75.0]


@pytest.mark.parametrize("safe_power", [77.0, 40.0])
def test_the_safe_core_keeps_its_place(sample_pool, mock_metrics, monkeypatch, safe_power):
    """The only two-color deck is shown however low it ranks, within the five."""
    powers = [80.0, 79.5, 79.0, 78.5, 78.0, safe_power]
    shown = _shown(monkeypatch, sample_pool, mock_metrics, powers, safe=5)
    assert [p for _, p in shown] == [80.0, 80.0, 79.5, 79.0, safe_power]
    assert "Safe Core" in shown[-1][0] and "16 Lands" in shown[1][0]


def test_first_deck_is_also_offered_with_16_lands(sample_pool, mock_metrics):
    """The second deck is the first with its best unused main-color spell in
    place of a land."""
    from src.advisor import deck_builder

    deck_builder.clear_deck_cache()
    try:
        results = suggest_deck(sample_pool, mock_metrics, Configuration())
    finally:
        deck_builder.clear_deck_cache()

    labels, decks = list(results), list(results.values())
    assert [i for i, label in enumerate(labels) if "16 Lands" in label] == [1]
    assert sum("Safe Core" in label for label in labels) == 1
    first, second = decks[:2]
    assert (_count(first["deck_cards"], True), _count(first["deck_cards"], False)) == (17, 23)
    assert (_count(second["deck_cards"], True), _count(second["deck_cards"], False)) == (16, 24)
    before, after = _names(first["deck_cards"]), _names(second["deck_cards"])
    (added,) = after.keys() - before.keys()
    assert added.startswith("Goblin")  # not the blue card
    assert {n: c for n, c in after.items() if n != added} == before
    assert added not in _names(second["sideboard_cards"])
    assert second["build_context"] == first["build_context"]
    assert second["rating"] == second["build_context"].score(
        second["deck_cards"], mock_metrics
    )[0]


def test_16_land_label_and_identity_include_the_added_spells_color(monkeypatch, mock_metrics):
    from src.advisor import deck_builder

    red = {"name": "Goblin", "types": ["Creature"], "colors": ["R"], "cmc": 2,
           "mana_cost": "{1}{R}", "deck_colors": {"All Decks": {"gihwr": 58.0}}}
    green = {**red, "name": "Bear", "colors": ["G"], "mana_cost": "{G}{G}",
             "deck_colors": {"All Decks": {"gihwr": 55.0}}}
    monkeypatch.setattr(deck_builder, "GLOBAL_DECK_CACHE", {})
    monkeypatch.setattr(deck_builder, "simulate_deck", lambda *args, **kwargs: {})
    results = suggest_deck([red] * 23 + [green], mock_metrics, None)
    (first, original), (label, alternate) = results.items()
    assert first.startswith("R ") and original["identity_colors"] == ["R"]
    assert label.startswith("R Splash G, 16 Lands ")
    assert alternate["colors"] == alternate["identity_colors"] == ["R", "G"]


def _seventeen_lands(sideboard, splash=()):
    """A red-green deck of 23 spells and 17 lands, as suggest_deck() describes it."""
    from src.advisor.deck_builder import BuildContext

    def card(name, cost, count=1, wr=56.0):
        return {
            "name": name, "types": ["Creature"], "colors": [], "cmc": 2,
            "mana_cost": cost, "count": count,
            "deck_colors": {"All Decks": {"gihwr": wr}},
        }

    def land(name, count, *types):
        return {"name": name, "types": ["Land", *types], "colors": [], "count": count}

    return {
        "deck_cards": [
            card("Bear", "{1}{G}", 12), card("Goblin", "{1}{R}", 11),
            land("Gruul Gate", 2),
            land("Forest", 8, "Basic"), land("Mountain", 7, "Basic"),
        ],
        "sideboard_cards": [card(*c) for c in sideboard],
        "build_context": BuildContext(("G", "R") + splash, splash, 42),
    }


def test_16_land_version_adds_a_copy_and_keeps_nonbasics(mock_metrics):
    """Another copy of a spell in the deck is counted, and nothing passed in changes."""
    from copy import deepcopy
    from src.advisor.deck_builder import sixteen_land_version

    # The blue card rates higher, but blue is only a splash.
    data = _seventeen_lands(
        [("Bear", "{1}{G}", 2, 56.0), ("Bird", "{1}{U}", 1, 65.0)], splash=("U",)
    )
    before = deepcopy(data)
    deck = sixteen_land_version(data, mock_metrics)
    assert data == before
    names = _names(deck)
    assert names == {"Bear": 13, "Goblin": 11, "Gruul Gate": 2}
    assert _count(deck, True) == 16


def test_no_16_land_version_without_a_spell_or_17_lands(mock_metrics):
    from src.advisor.deck_builder import sixteen_land_version

    off_color = _seventeen_lands([("Bird", "{1}{U}", 1, 65.0)])
    assert sixteen_land_version(off_color, mock_metrics) is None
    unrated = _seventeen_lands([("Mystery", "{1}{G}", 1, 0.0)])
    assert sixteen_land_version(unrated, mock_metrics) is None
    short = _seventeen_lands([("Wolf", "{1}{G}", 1, 58.0)])
    short["deck_cards"][-1]["count"] = 8
    assert sixteen_land_version(short, mock_metrics) is None
