"""
src/advisor/builds.py
The builds of a pool: which ones the app tries, and what each is worth.

draft_builds() is the one place that knows the color pairs and kinds of build
to try and which colors are a splash. Suggest Deck ranks its builds, and value
to the deck takes the best score.
"""

from dataclasses import dataclass
from typing import NamedTuple

from src import constants
from src.advisor.deck_scorer import (
    calculate_holistic_score,
    get_card_rating,
    identify_top_pairs,
)
from src.advisor.mana_base import (
    calculate_dynamic_mana_base,
    count_fixing,
    get_strict_colors,
    is_castable,
    select_useful_lands,
)
from src.card_utils import get_functional_cmc, overall_win_rate, stack_cards
from src.mana_cost import mana_color_demand, off_color_requirements

CONSISTENT = "consistent"
SPLASH = "splash"
SOUP = "soup"


def active_deck_colors(pips):
    """The colors a deck's spells ask for, most pips first."""
    return sorted((c for c, n in pips.items() if n > 0), key=lambda c: -pips[c])


def score_build(deck, colors, pool_size, metrics, splash=(), tier_data=None):
    """A built deck's (score, breakdown), as Suggest Deck ranks its decks.

    colors are the colors the deck was built in and splash the ones among them
    that are a splash. The rest are its main colors; any other color its spells
    need is a splash too."""
    spells = [c for c in deck if "Land" not in c.get("types", [])]
    active = active_deck_colors(mana_color_demand(spells, colors))
    main = [c for c in colors if c not in splash]
    return calculate_holistic_score(
        deck,
        active,
        pool_size,
        metrics,
        tier_data,
        splash_colors=[c for c in active if c not in main],
    )


class BuildContext(NamedTuple):
    """Inputs to Power that cannot be recovered from a suggested deck's cards."""

    colors: tuple[str, ...]
    splash: tuple[str, ...]
    pool_size: int

    def score(self, deck, metrics, tier_data=None):
        return score_build(
            deck, self.colors, self.pool_size, metrics, self.splash, tier_data
        )


@dataclass(frozen=True)
class Build:
    """A main deck made from a pool, with the inputs that scored it.

    notes names the score's adjustments. The sideboard and the simulation are
    left to the callers that show a build: value to the deck scores about a
    dozen builds for every card in a pack and needs neither."""

    kind: str
    main: list[dict]
    context: BuildContext
    score: float
    notes: str


def single_copies(cards):
    """One entry per copy, as the build functions expect."""
    copies = []
    for card in cards:
        count = card.get("count", 1)
        if count == 1:
            copies.append(card)
        elif count > 1:
            copies.extend([{**card, "count": 1}] * count)
    return copies


def draft_builds(pool, metrics, tier_data=None):
    """The scored builds of a draft pool, in the order they are tried: consistent
    and splash for each leading color pair, then the soup.

    Pool entries may be stacked or one per copy. A build the pool can't make is
    left out, but one short of spells is not: its score says so."""
    pool = single_copies(pool)
    builds = []

    def add(kind, main, colors, splash=()):
        if main:
            context = BuildContext(tuple(colors), tuple(splash), len(pool))
            score, notes = context.score(main, metrics, tier_data)
            builds.append(Build(kind, main, context, score, notes))

    for pair in identify_top_pairs(pool, metrics, tier_data):
        add(CONSISTENT, build_variant_consistency(pool, pair, metrics, tier_data), pair)
        main, splash = build_variant_greedy(pool, pair, metrics, tier_data)
        add(SPLASH, main, [*pair, splash], (splash,))
    main, colors = build_variant_soup(pool, metrics, tier_data)
    add(SOUP, main, colors[:3])
    return builds


def build_variant_consistency(pool, colors, metrics, tier_data=None):
    candidates = [
        c
        for c in pool
        if is_castable(c, colors, strict=True) and "Land" not in c.get("types", [])
    ]
    candidates.sort(
        key=lambda c: get_card_rating(c, colors, metrics, tier_data), reverse=True
    )
    spells, non_basic_lands = (
        candidates[:23],
        select_useful_lands(pool, colors, metrics),
    )

    total_lands_needed = 40 - len(spells)
    if len(non_basic_lands) > total_lands_needed:
        non_basic_lands.sort(
            key=overall_win_rate,
            reverse=True,
        )
        non_basic_lands = non_basic_lands[:total_lands_needed]

    needed_basics = max(0, total_lands_needed - len(non_basic_lands))
    basics = calculate_dynamic_mana_base(
        spells, non_basic_lands, colors, forced_count=needed_basics
    )
    return stack_cards(spells + non_basic_lands + basics)


def build_variant_greedy(pool, colors, metrics, tier_data=None):
    global_mean, global_std = metrics.get_metrics("All Decks", constants.DATA_FIELD_GIHWR_ESTIMATE)
    if global_mean == 0.0:
        global_mean = 54.0
    if global_std == 0.0:
        global_std = 4.0

    fixing_sources = count_fixing(pool)
    splash_candidates, best_rating = [], global_mean - (global_std * 0.5)

    for card in pool:
        off_color = off_color_requirements(card, colors)
        if not off_color or "Land" in card.get("types", []):
            continue
        rating = get_card_rating(card, ["All Decks"], metrics, tier_data)
        # A one-color splash must satisfy every remaining symbol. A hybrid
        # can supply either route; genuine {U}{R} gold has no one-color route.
        for splash_col in constants.CARD_COLORS:
            if not all(splash_col in options for options in off_color):
                continue
            total_fixing = fixing_sources.get(splash_col, 0)
            # Two real sources: the old check added this same count twice
            # against a threshold of 3.
            if len(off_color) > 1 and not (
                len(off_color) == 2 and get_functional_cmc(card) >= 5
                and total_fixing >= 2
            ):
                continue
            if rating > best_rating and total_fixing >= 1:
                splash_candidates.append((card, splash_col, rating))

    if not splash_candidates:
        return None, ""

    splash_candidates.sort(key=lambda x: x[2], reverse=True)
    best_splash_col = splash_candidates[0][1]
    # A splash is 2-3 cards depending on fixing, not a third color pillar.
    # Filling thin main colors with unlimited splash cards produced "splash"
    # decks with 6 off-color spells on 2 sources.
    splash_cap = 3 if fixing_sources.get(best_splash_col, 0) >= 3 else 2
    splash = [
        (rating, True, card) for card, col, rating in splash_candidates if col == best_splash_col
    ][:splash_cap]

    # Splash cards compete with the pair's own on rating. They used to replace
    # the 23rd spell, one of them, whether or not they were better.
    rated = [
        (get_card_rating(c, colors, metrics, tier_data), False, c)
        for c in pool
        if is_castable(c, colors, strict=True) and "Land" not in c.get("types", [])
    ] + splash
    rated.sort(key=lambda x: x[0], reverse=True)
    chosen = rated[:23]
    deck_spells = [card for _, _, card in chosen]
    if len(deck_spells) < 20 or not any(is_splash for _, is_splash, _ in chosen):
        # Even a capped splash can't make this pair a real deck, or no splash
        # card is good enough to make it.
        return None, ""

    target_colors = colors + [best_splash_col]
    non_basic_lands = select_useful_lands(pool, target_colors, metrics)

    total_lands_needed = 40 - len(deck_spells)
    if len(non_basic_lands) > total_lands_needed:
        non_basic_lands.sort(
            key=overall_win_rate,
            reverse=True,
        )
        non_basic_lands = non_basic_lands[:total_lands_needed]

    needed_basics = max(0, total_lands_needed - len(non_basic_lands))
    basics = calculate_dynamic_mana_base(
        deck_spells, non_basic_lands, target_colors, forced_count=needed_basics
    )
    return stack_cards(deck_spells + non_basic_lands + basics), best_splash_col


def build_variant_curve(pool, colors, metrics, tier_data=None):
    candidates = [
        c
        for c in pool
        if is_castable(c, colors, strict=True) and "Land" not in c.get("types", [])
    ]

    def tempo_rating(card):
        base = get_card_rating(card, colors, metrics, tier_data)
        cmc = get_functional_cmc(card)
        if cmc <= 2:
            return base + 4.0
        if cmc >= 5:
            return base - 8.0
        return base

    candidates.sort(key=tempo_rating, reverse=True)
    spells, non_basic_lands = (
        candidates[:24],
        select_useful_lands(pool, colors, metrics),
    )

    total_lands_needed = 40 - len(spells)
    if len(non_basic_lands) > total_lands_needed:
        non_basic_lands.sort(
            key=overall_win_rate,
            reverse=True,
        )
        non_basic_lands = non_basic_lands[:total_lands_needed]

    needed_basics = max(0, total_lands_needed - len(non_basic_lands))
    basics = calculate_dynamic_mana_base(
        spells, non_basic_lands, colors, forced_count=needed_basics
    )
    return stack_cards(spells + non_basic_lands + basics)


def build_variant_soup(pool, metrics, tier_data=None):
    candidates = [c for c in pool if "Land" not in c.get("types", [])]

    def soup_rating(card):
        base, tags = (
            get_card_rating(card, ["All Decks"], metrics, tier_data),
            card.get("tags", []),
        )
        text, name = (
            str(card.get("oracle_text", card.get("text", ""))).lower(),
            str(card.get("name", "")).lower(),
        )

        is_fixer = "fixing_ramp" in tags or any(
            fn in name for fn in constants.FIXING_NAMES
        )
        if not is_fixer:
            universal_phrases = [
                "any color",
                "any one color",
                "any type",
                "chosen color",
                "{w}, {u}, {b}, {r}, or {g}",
                "search your library for a basic",
                "create a treasure",
                "treasure token",
                "basic landcycling",
            ]
            if any(phrase in text for phrase in universal_phrases):
                is_fixer = True
        return base + 5.0 if is_fixer else base

    candidates.sort(key=soup_rating, reverse=True)
    spells = candidates[:23]
    if not spells:
        return None, []

    soup_colors = get_strict_colors(spells)
    if not soup_colors:
        soup_colors = ["W", "U", "B", "R", "G"]
    non_basic_lands = select_useful_lands(pool, soup_colors, metrics)

    total_lands_needed = 40 - len(spells)
    if len(non_basic_lands) > total_lands_needed:
        non_basic_lands.sort(
            key=overall_win_rate,
            reverse=True,
        )
        non_basic_lands = non_basic_lands[:total_lands_needed]

    needed_basics = max(0, total_lands_needed - len(non_basic_lands))
    basics = calculate_dynamic_mana_base(
        spells, non_basic_lands, soup_colors, forced_count=needed_basics
    )
    return stack_cards(spells + non_basic_lands + basics), soup_colors
