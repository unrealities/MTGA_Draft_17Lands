import pytest
from src.sealed_logic import (
    HeuristicEvaluator,
    SealedSession,
    SealedVariant,
    generate_sealed_shells,
)
from src.constants import DATA_FIELD_NAME


def test_load_session_clamps_restored_counts_to_pool(tmp_path, monkeypatch):
    from src import constants

    monkeypatch.setattr(constants, "TEMP_FOLDER", str(tmp_path))
    session = SealedSession("shared_slot")
    session.load_pool([{"name": "Shared", "count": 2}, {"name": "Gone"}])
    session.move_to_main("Shared", 2)
    session.move_to_main("Gone")
    session.move_to_main("Forest", 17)
    session.create_variant("Copy", copy_from="Build 1")
    session.save_session()

    restored = SealedSession.load_session("shared_slot", [{"name": "Shared", "count": 1}])

    assert restored is not None
    for variant in restored.variants.values():
        assert variant.main_deck_counts == {"Shared": 1, "Forest": 17}


def test_heuristic_evaluator():
    """Verify Day-1 card evaluation applies logic to metadata."""

    # Premium 2-drop removal
    premium_removal = {"rarity": "uncommon", "cmc": 2, "tags": ["removal"]}
    score = HeuristicEvaluator.evaluate(premium_removal)
    assert score == 60.0  # 54 (uncommon) + 6 (premium removal) = 60.0

    # Clunky vanilla creature (should be penalized)
    vanilla_beater = {"rarity": "common", "cmc": 6, "types": ["Creature"], "tags": []}
    score2 = HeuristicEvaluator.evaluate(vanilla_beater)
    assert score2 == 48.0  # 52 (common) - 4 (vanilla >= 5cmc) = 48.0

    # Evasive threat
    evasion_threat = {
        "rarity": "rare",
        "cmc": 3,
        "types": ["Creature"],
        "tags": ["evasion"],
    }

    score3 = HeuristicEvaluator.evaluate(evasion_threat)
    assert score3 == 61.5  # 58 (rare) + 2.5 (evasion) + 1.0 (3cmc Creature) = 61.5


def test_sealed_session_variant_management():
    session = SealedSession("test_id")
    pool = [
        {DATA_FIELD_NAME: "Card A", "count": 2},
        {DATA_FIELD_NAME: "Plains", "types": ["Basic", "Land"]},
    ]
    session.load_pool(pool)

    # Ensure it created a default build
    assert len(session.variants) == 1
    assert "Build 1" in session.variants

    # Move card to main
    assert session.move_to_main("Card A", 1) is True
    assert session.variants["Build 1"].main_deck_counts["Card A"] == 1

    # Move second card
    assert session.move_to_main("Card A", 1) is True

    # Fail to move third card (only 2 in pool)
    assert session.move_to_main("Card A", 1) is False

    # Basic lands should be infinite
    assert session.move_to_main("Plains", 17) is True

    # Check Active Deck Retrieval
    main, sb = session.get_active_deck_lists()

    # Main has Card A x2, Plains x17
    assert sum(c["count"] for c in main) == 19
    # Sideboard is empty since both copies of Card A are in the main deck
    assert len(sb) == 0


def test_moves_accept_the_front_name_of_a_double_faced_card():
    session = SealedSession("double_faced")
    session.load_pool([{"name": "Front // Back", "count": 2}])

    assert session.move_to_main("Front", 2) is True
    assert session.variants["Build 1"].main_deck_counts == {"Front // Back": 2}

    session.move_to_sideboard("Front")
    assert session.variants["Build 1"].main_deck_counts == {"Front // Back": 1}


def test_drafted_basics_are_not_listed_in_the_sideboard():
    session = SealedSession("basics")
    session.load_pool([{"name": "Bear"}, {"name": "Forest", "count": 3}])

    _, sideboard = session.get_active_deck_lists()

    assert [c["name"] for c in sideboard] == ["Bear"]


def test_restored_builds_keep_only_the_owned_snow_lands(tmp_path, monkeypatch):
    from src import constants

    monkeypatch.setattr(constants, "TEMP_FOLDER", str(tmp_path))
    pool = [{"name": "Snow-Covered Island", "types": ["Land", "Basic"]}]
    session = SealedSession("snow")
    session.load_pool(pool)
    assert session.move_to_main("Snow-Covered Island", 2) is False
    # Builds saved by earlier versions can hold more copies than the pool.
    session.variants["Build 1"].main_deck_counts = {"Snow-Covered Island": 5, "Wastes": 2}
    session.save_session()

    restored = SealedSession.load_session("snow", pool)

    assert restored.variants["Build 1"].main_deck_counts == {"Snow-Covered Island": 1}


def test_auto_lands_moves_nonbasics_that_do_not_fit_to_the_sideboard():
    session = SealedSession("auto_lands")
    session.load_pool(
        [
            {"name": "Bear", "count": 38, "types": ["Creature"], "colors": ["G"],
             "mana_cost": "{1}{G}", "cmc": 2},
            {"name": "Dual", "count": 4, "types": ["Land"]},
        ]
    )
    session.move_to_main("Bear", 38)
    session.move_to_main("Dual", 4)

    session.apply_auto_lands()

    main, sideboard = session.get_active_deck_lists()
    assert {c["name"]: c["count"] for c in main} == {"Bear": 38, "Dual": 2}
    assert {c["name"]: c["count"] for c in sideboard} == {"Dual": 2}


def test_auto_lands_counts_stacked_spell_copies():
    session = SealedSession("auto_lands")
    session.load_pool(
        [
            {"name": f"Spell {i}", "count": 2 if i < 3 else 1, "types": ["Creature"],
             "colors": ["G"], "mana_cost": "{1}{G}", "cmc": 2}
            for i in range(20)
        ]
    )
    for card in session.master_pool:
        session.move_to_main(card["name"], card["count"])

    session.apply_auto_lands()

    assert session.variants["Build 1"].main_deck_counts["Forest"] == 17


def test_generate_sealed_shells(monkeypatch):
    """Verify AI generates shells based on the pool."""
    # We must mock metrics and holistic scoring since it relies on dataset
    session = SealedSession("test_id")
    pool = []

    # Generate 40 playable green/red cards to simulate a pool
    for i in range(40):
        pool.append(
            {
                DATA_FIELD_NAME: f"GR Card {i}",
                "colors": ["G", "R"],
                "cmc": 2,
                "types": ["Creature"],
                "deck_colors": {"All Decks": {"gihwr": 55.0}},
            }
        )

    session.load_pool(pool)

    mock_metrics = type(
        "MockMetrics", (), {"get_metrics": lambda self, c, f: (55.0, 4.0)}
    )()

    generate_sealed_shells(session, mock_metrics, None)

    # The first shell is the open one; no card here can be splashed
    names = list(session.variants)
    assert [name.split(" (")[0] for name in names] == ["Safe 2-Color", "Aggro Curve"]
    assert session.active_variant_name == names[0]
    for variant in session.variants.values():
        assert sum(variant.main_deck_counts.values()) == 40


def test_shells_need_forty_cards_and_count_copies():
    """A pool under 40 keeps the player's builds; stacked entries count each copy."""
    metrics = type("Metrics", (), {"get_metrics": lambda self, c, f: (55.0, 4.0)})()
    elf = {"colors": ["G"], "mana_cost": "{G}", "cmc": 1, "types": ["Creature"],
           "deck_colors": {"All Decks": {"gihwr": 58.0}}}

    small = SealedSession("small")
    small.load_pool([{**elf, "name": f"Elf {i}", "count": 1} for i in range(39)])
    generate_sealed_shells(small, metrics)
    assert list(small.variants) == ["Build 1"]

    stacked = SealedSession("stacked")
    stacked.load_pool([{**elf, "name": f"Elf {i}", "count": 2} for i in range(20)])
    generate_sealed_shells(stacked, metrics)
    main, _ = stacked.get_active_deck_lists()
    assert sum(c["count"] for c in main if "Creature" in c["types"]) == 23


def test_shell_titles_show_suggest_decks_score():
    """Green and blue lead, but the splash deck plays no blue card, so it isn't
    charged for a third color: it scores 89, and 86 with one."""
    def card(name, color, gihwr, **fields):
        return {
            "name": name, "types": ["Creature"], "colors": [color], "cmc": 3,
            "mana_cost": f"{{2}}{{{color}}}", "count": 1, "tags": [],
            "deck_colors": {"All Decks": {"gihwr": gihwr}},
        } | fields

    pool = [card(f"Elf {i}", "G", 60.0) for i in range(24)]
    pool += [card(f"Drake {i}", "U", 54.5) for i in range(20)]
    pool += [card("Dragon", "R", 66.0)]
    pool += [card("Vista", "R", 55.0, types=["Land"], mana_cost="", cmc=0,
                  text="{T}: Add {G} or {R}.", tags=["fixing_ramp"])]
    session = SealedSession("titles")
    session.load_pool(pool)
    metrics = type("Metrics", (), {"get_metrics": lambda self, c, f: (55.0, 4.0)})()
    generate_sealed_shells(session, metrics)
    assert "Greedy Splash (+R) [89]" in session.variants
