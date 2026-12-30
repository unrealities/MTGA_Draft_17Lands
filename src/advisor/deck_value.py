"""
src/advisor/deck_value.py
Value to the deck: how much a card would add to the best deck its pool can build.

V(pool) is the deck score of the best of the app's quick builds of the pool
(draft_builds in src/advisor/builds.py), the ones Suggest Deck ranks.

A pool partway through the draft is short of a deck. So it is always padded with
a deck's worth of average filler cards: colorless 3-mana creatures rated at the
set's mean GIH WR. A slot still empty is one a later pick can fill, so a card
adds value when it beats what an average card would do there.

The deck-value experiments (fork branch exp/deck-value,
experiments/2026-11-22-deck-value) found that this value, blended into the
advisor's score, drafts decks the deck score rates higher, on card ratings that
didn't see the drafts it was judged on, without picking worse cards by rank.
Padding used to fade out as the pool grew. Keeping it whole drafts better decks,
and so does counting a value below zero as zero, which the advisor does (branch
exp/replacement-value, experiments/2026-12-25-replacement-value).

The deck score can't see nonbasic lands in a deck of one or two colors, so V adds
what its strong lands are worth (land_value.py).
"""

from src import constants
from src.advisor.builds import active_deck_colors, draft_builds
from src.advisor.land_value import strong_land_points
from src.mana_cost import mana_color_demand

# A deck's spells, as the deck score counts them.
DECK_SPELLS = 23
FILLER_CMC = 3
FILLER_GIHWR_FALLBACK = 54.0
# Deck score points for each win-rate point a card adds to a deck.
SCORE_PER_WIN_RATE_POINT = 0.80


def make_fillers(count, metrics):
    """count average cards that fit any deck: colorless 3-mana creatures."""
    mean = 0.0
    if metrics:
        mean, _ = metrics.get_metrics("All Decks", constants.DATA_FIELD_GIHWR_ESTIMATE)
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
    builds = draft_builds([*pool, *fillers], metrics, tier_data)
    return max(
        (build.score + _strong_land_score(build.main, build.context.colors) for build in builds),
        default=0.0,
    )


def _strong_land_score(deck, colors):
    """Deck score points for the strong lands of a deck of one or two colors.
    With more colors the deck score already prices fixing."""
    spells = [card for card in deck if "Land" not in card.get("types", [])]
    active = active_deck_colors(mana_color_demand(spells, colors))
    if not 1 <= len(active) <= 2:
        return 0.0
    return SCORE_PER_WIN_RATE_POINT * sum(
        strong_land_points(card, active) * card.get("count", 1) for card in deck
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

    fillers = make_fillers(DECK_SPELLS, metrics)
    base = pool_value(pool, metrics, fillers, tier_data)
    return {
        name: pool_value([*pool, card], metrics, fillers, tier_data) - base
        for name, card in candidates.items()
    }
