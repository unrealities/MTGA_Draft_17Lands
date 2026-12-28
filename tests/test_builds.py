"""
tests/test_builds.py
The builds of a draft pool: which are tried, how they are scored, and that
Suggest Deck and value to the deck use the same ones.
"""

from unittest.mock import MagicMock

import pytest

from src.advisor import deck_builder
from src.advisor.builds import CONSISTENT, SOUP, SPLASH, draft_builds
from src.advisor.deck_value import pool_value


@pytest.fixture
def metrics():
    m = MagicMock()
    m.get_metrics.return_value = (55.0, 4.0)
    return m


def card(name, color, gihwr=56.0, count=1):
    return {
        "name": name,
        "types": ["Creature"],
        "colors": [color],
        "mana_cost": f"{{2}}{{{color}}}",
        "cmc": 3,
        "count": count,
        "tags": [],
        "deck_colors": {"All Decks": {"gihwr": gihwr}},
    }


def splash_pool():
    """Green and red playables, a blue bomb and the land to splash it."""
    fixer = {
        "name": "Vista", "types": ["Land"], "colors": ["G", "U"], "count": 1,
        "text": "{T}: Add {G} or {U}.", "tags": ["fixing_ramp"],
        "deck_colors": {"All Decks": {"gihwr": 56.0}},
    }
    return (
        [card(f"Elf {i}", "G") for i in range(12)]
        + [card(f"Goblin {i}", "R") for i in range(12)]
        + [card("Dragon", "U", 66.0), fixer]
    )


def copies(cards):
    return sum(c.get("count", 1) for c in cards)


def test_builds_come_pair_by_pair_and_the_soup_last(metrics):
    builds = draft_builds(splash_pool(), metrics)
    assert builds[-1].kind == SOUP
    assert [b.kind for b in builds].count(SOUP) == 1
    pairs = []
    for build in builds[:-1]:
        main = [c for c in build.context.colors if c not in build.context.splash]
        if build.kind == CONSISTENT:
            assert build.context.splash == ()
            pairs.append(main)
        else:  # a splash build follows the consistent one of its pair
            assert build.kind == SPLASH and main == pairs[-1]
    assert len(pairs) == len({frozenset(p) for p in pairs}) == 6
    assert all(copies(b.main) == 40 for b in builds)


def test_a_splash_is_priced_as_a_splash(metrics):
    """Its color is recorded as a splash, not as a third main color."""
    (build,) = [
        b for b in draft_builds(splash_pool(), metrics)
        if b.kind == SPLASH and set(b.context.colors) == {"G", "R", "U"}
        and b.context.splash == ("U",)
    ]
    assert "Dragon" in {c["name"] for c in build.main}
    assert "Splash" in build.notes and "Three Colors" not in build.notes


def test_a_build_keeps_what_its_score_was_made_from(metrics):
    pool = splash_pool()
    for build in draft_builds(pool, metrics):
        assert build.context.pool_size == len(pool)
        assert build.context.score(build.main, metrics) == (build.score, build.notes)


def test_no_splash_build_without_fixing(metrics):
    pool = [c for c in splash_pool() if "Land" not in c["types"]]
    assert SPLASH not in {b.kind for b in draft_builds(pool, metrics)}


def test_an_empty_pool_has_no_builds(metrics):
    assert draft_builds([], metrics) == []


def test_stacked_cards_count_once_per_copy(metrics):
    single = [card("Elf", "G")] * 12 + [card("Goblin", "R")] * 12
    stacked = [card("Elf", "G", count=12), card("Goblin", "R", count=12)]
    assert draft_builds(stacked, metrics) == draft_builds(single, metrics)


def test_suggest_deck_counts_every_copy_of_a_stack(metrics, monkeypatch):
    monkeypatch.setattr(deck_builder, "GLOBAL_DECK_CACHE", {})
    monkeypatch.setattr(deck_builder, "simulate_deck", lambda *a, **kw: {})
    stacked = [card(f"Elf {i}", "G", count=2) for i in range(10)]
    stacked += [card(f"Goblin {i}", "R", count=2) for i in range(10)]
    first = next(iter(deck_builder.suggest_deck(stacked, metrics, None).values()))
    spells = [c for c in first["deck_cards"] if "Land" not in c["types"]]
    assert (copies(spells), copies(first["sideboard_cards"])) == (23, 17)
    assert first["build_context"].pool_size == 40


def test_progress_names_each_pair_once_before_its_decks(metrics, monkeypatch):
    monkeypatch.setattr(deck_builder, "GLOBAL_DECK_CACHE", {})
    monkeypatch.setattr(deck_builder, "simulate_deck", lambda *a, **kw: {})
    seen = []
    deck_builder.suggest_deck(splash_pool(), metrics, None, progress_callback=seen.append)
    statuses = [m["status"] for m in seen if "status" in m]
    assert "status" in seen[0]
    assert len(statuses) == len(set(statuses)) == 7
    assert "Analyzing RG Archetypes..." in statuses[:-1]
    assert statuses[-1] == "Analyzing Domain / Soup..."


def test_tier_grade_rates_a_card_without_data(metrics):
    pool = splash_pool()[:23] + [card("New Rare", "G", 0.0)]
    tier = MagicMock()
    tier.ratings = {"New Rare": MagicMock(rating="A+")}
    plain = max(b.score for b in draft_builds(pool, metrics))
    graded = max(b.score for b in draft_builds(pool, metrics, {"expert": tier}))
    assert graded > plain


def test_suggest_deck_leads_with_the_build_deck_value_counts(metrics, monkeypatch):
    """For a full pool, its value is the deck score of the deck shown first."""
    monkeypatch.setattr(deck_builder, "GLOBAL_DECK_CACHE", {})
    monkeypatch.setattr(deck_builder, "simulate_deck", lambda *a, **kw: {})
    pool = splash_pool() + [card(f"Bear {i}", "G", 54.0) for i in range(16)]
    first = next(iter(deck_builder.suggest_deck(pool, metrics, None).values()))
    assert first["rating"] == pool_value(pool, metrics)
