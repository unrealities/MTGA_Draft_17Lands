"""
src/advisor/deck_value.py
Value to the deck: how much a card would add to the best deck its pool can build.

V(pool) is the deck score of the best of the app's quick builds of the pool
(consistency, curve and greedy in each of identify_top_pairs' color pairs, plus
the soup), each scored as Suggest Deck scores its decks (score_build).

A pool partway through the draft is short of a deck, and the deck score charges
for missing spells only below a count scaled to the pool's size. Built as it is,
an early pool would lose value from any good card rated below its current mean.
So the pool is padded first with average filler cards: colorless 3-mana
creatures rated at the set's mean GIH WR. There are 22 at the first pick, fading
to none by the last, so early picks come down to a card's quality and how it
fits a color pair, and later ones to what the real pool can build.

The deck-value experiments (fork branch exp/deck-value,
experiments/2026-11-22-deck-value) found that this value, blended into the
advisor's score, drafts decks the deck score rates higher, on card ratings that
didn't see the drafts it was judged on, without picking worse cards by rank.
"""

from src.advisor.deck_builder import (
    build_variant_consistency,
    build_variant_curve,
    build_variant_greedy,
    build_variant_soup,
    score_build,
)
from src.advisor.deck_scorer import identify_top_pairs

# A full draft's picks and a deck's spells, as the deck score counts them.
PICKS = 42
DECK_SPELLS = 23
FILLER_CMC = 3
FILLER_GIHWR_FALLBACK = 54.0


def filler_count(pool_size):
    """Fillers to pad a pool of pool_size cards with, before its next pick."""
    return max(0, round(DECK_SPELLS * (PICKS - 1 - pool_size) / PICKS))


def make_fillers(count, metrics):
    """count average cards that fit any deck: colorless 3-mana creatures."""
    mean, _ = metrics.get_metrics("All Decks", "gihwr") if metrics else (0.0, 0.0)
    gihwr = mean or FILLER_GIHWR_FALLBACK
    return [
        {
            "name": f"Deck Value Filler {i + 1}",
            "types": ["Creature"],
            "colors": [],
            "mana_cost": "{3}",
            "cmc": FILLER_CMC,
            "tags": [],
            "deck_colors": {"All Decks": {"gihwr": gihwr}},
        }
        for i in range(count)
    ]


def pool_value(pool, metrics, fillers=(), tier_data=None):
    """V: the best deck score among the quick builds of pool plus fillers."""
    return _best_score(_single_copies(pool) + _single_copies(fillers), metrics, tier_data)


def _single_copies(cards):
    """Quick builders take one entry per available copy."""
    copies = []
    for card in cards:
        count = card.get("count", 1)
        if count == 1:
            copies.append(card)
        elif count > 1:
            copies.extend([{**card, "count": 1}] * count)
    return copies


def _best_score(full, metrics, tier_data):
    builds = []
    for pair in identify_top_pairs(full, metrics, tier_data):
        builds.append((build_variant_consistency(full, pair, metrics, tier_data), pair, ()))
        builds.append((build_variant_curve(full, pair, metrics, tier_data), pair, ()))
        deck, splash = build_variant_greedy(full, pair, metrics, tier_data)
        if splash:
            builds.append((deck, pair + [splash], (splash,)))
        else:
            builds.append((deck, pair, ()))
    deck, colors = build_variant_soup(full, metrics, tier_data)
    builds.append((deck, colors[:3] if colors else ["All Decks"], ()))
    return max(
        (
            score_build(deck, colors, len(full), metrics, splash, tier_data)[0]
            for deck, colors, splash in builds
            if deck
        ),
        default=0.0,
    )


def marginal_values(pack, pool, metrics, tier_data=None):
    """{card name: V(pool + card) - V(pool)} for each distinct card in pack.

    pool is the cards taken so far. Both values use the same fillers, so the
    differences rank the pack's cards by what each adds to the pool's best deck."""
    candidates = {}
    for card in pack:
        name = card.get("name", "")
        if name and card.get("count", 1) > 0 and name not in candidates:
            candidates[name] = {**card, "count": 1}
    if not candidates:
        return {}

    copies = _single_copies(pool)
    fillers = make_fillers(filler_count(len(copies)), metrics)
    base = _best_score(copies + fillers, metrics, tier_data)
    return {
        name: _best_score(copies + [card] + fillers, metrics, tier_data) - base
        for name, card in candidates.items()
    }
