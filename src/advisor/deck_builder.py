"""
src/advisor/deck_builder.py
AI Deck Suggester and Auto-Optimizer. Generates distinct archetype variants.
"""

import logging
from typing import NamedTuple

from src import constants
from src.card_utils import get_functional_cmc, overall_win_rate, stack_cards
from src.utils import normalize_color_string
from src.mana_cost import mana_color_demand, off_color_requirements
from src.advisor.mana_base import (
    is_castable,
    select_useful_lands,
    calculate_dynamic_mana_base,
    count_fixing,
    get_strict_colors,
)
from src.advisor.deck_scorer import (
    get_card_rating,
    identify_top_pairs,
    calculate_holistic_score,
    estimate_record,
)

logger = logging.getLogger(__name__)
GLOBAL_DECK_CACHE = {}

# The best safe (at most two identity colors) deck is always shown and labeled
# Safe Core, since the user always wants a non-soupy option, but it keeps its
# place in score order. It used to move to first place within six points of
# the top deck; on 17Lands pools that cost about a point of game win rate
# where it fired (experiments/2026-12-17-same-pool).

# For each swap, Auto-Optimize tries this many deck spells against this many
# sideboard spells.
OPTIMIZE_CANDIDATES = 5


def simulate_deck(deck_list, iterations=10000, seed=0):
    """Run the mana simulator.

    Importing it loads numba, which takes about a second, so that waits until
    a deck needs simulating instead of delaying startup.
    """
    from src.advisor.simulator import simulate_deck as run_simulation

    return run_simulation(deck_list, iterations=iterations, seed=seed)


def deck_identity_colors(data):
    """A deck's mana identity, ignoring incidental single-pip splashes."""
    ident = data.get("identity_colors")
    return ident if ident is not None else data.get("colors", [])


def select_safe_deck_index(final_list):
    """Index of the <=2-color deck to feature as the 'safe' (non-soupy) option.

    The user always wants at least one single- or dual-color deck, even with
    poor mana, so this returns -1 only when the pool genuinely can't form one.
    Among the <=2-color decks it prefers complete decks over incomplete ones,
    then higher power."""
    candidates = [
        i
        for i, (_, data) in enumerate(final_list)
        if len(deck_identity_colors(data)) <= 2
    ]
    if not candidates:
        return -1

    def rank(i):
        data = final_list[i][1]
        complete = "Incomplete Deck" not in (data.get("breakdown") or "")
        # Among near-equal decks (rating rounded), prefer the one with the
        # fewest actual colors so the "safe" pick has the tightest mana rather
        # than the most incidental splashes.
        return (
            complete,
            round(data.get("rating", 0.0)),
            -len(data.get("colors", [])),
        )

    return max(candidates, key=rank)
    return -1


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

    def score(self, deck, metrics):
        return score_build(deck, self.colors, self.pool_size, metrics, splash=self.splash)


def clear_deck_cache():
    GLOBAL_DECK_CACHE.clear()


def get_sideboard(pool, deck_stacked):
    pool_stacked = stack_cards(pool)
    sideboard = []
    deck_counts = {c.get("name"): c.get("count", 1) for c in deck_stacked}
    for c in pool_stacked:
        name = c.get("name")
        total_count = c.get("count", 1)
        used_count = deck_counts.get(name, 0)
        sb_count = total_count - used_count
        if sb_count > 0:
            sideboard.append({**c, "count": sb_count})
    return sideboard


def _swap_one(deck, sb, out_card, in_card):
    """Move one copy of `out_card` from the deck to the sideboard and one copy
    of `in_card` from the sideboard to the deck."""

    def take_one(cards, name):
        result, taken = [], False
        for c in cards:
            if not taken and c["name"] == name:
                taken = True
                if c.get("count", 1) > 1:
                    result.append({**c, "count": c.get("count", 1) - 1})
            else:
                result.append(c)
        return result

    def add_one(cards, card):
        for i, c in enumerate(cards):
            if c["name"] == card["name"]:
                bumped = {**c, "count": c.get("count", 1) + 1}
                return cards[:i] + [bumped] + cards[i + 1 :]
        return cards + [{**card, "count": 1}]

    new_deck = add_one(take_one(deck, out_card["name"]), in_card)
    new_sb = add_one(take_one(sb, in_card["name"]), out_card)
    return new_deck, new_sb


def _rated_spells(cards, archetype_key, *, strongest_first=False):
    """Rank spells by archetype GIH win rate, falling back to All Decks."""

    def get_wr(c):
        ratings = c.get("deck_colors", {})
        pair_wr = float(ratings.get(archetype_key, {}).get("gihwr") or 0)
        return pair_wr or float(ratings.get("All Decks", {}).get("gihwr") or 0)

    def rank(entry):
        wr, card = entry
        # Match Custom Deck on ties so its post-swap sort cannot change the
        # fifth candidate. Only the win rate reverses for the sideboard.
        return (-wr if strongest_first else wr, card.get("cmc", 0), card["name"])

    rated = [(get_wr(c), c) for c in cards if "Land" not in c.get("types", [])]
    return sorted((x for x in rated if x[0] > 0), key=rank)


def _best_swap(deck, sb, archetype_key, colors, score):
    """The one-copy swap that raises the deck score most among the shortlisted
    spells, as (deck, sideboard, (cut, added)). None if no swap raises it."""
    weakest = [c for _, c in _rated_spells(deck, archetype_key)][:OPTIMIZE_CANDIDATES]
    castable = [c for c in sb if is_castable(c, colors, strict=True)]
    strongest = _rated_spells(castable, archetype_key, strongest_first=True)
    strongest = [c for _, c in strongest][:OPTIMIZE_CANDIDATES]
    base_score = score(deck) if weakest and strongest else 0.0
    swaps = []
    for out_card in weakest:
        for in_card in strongest:
            if out_card["name"] == in_card["name"]:
                continue
            new_deck, new_sb = _swap_one(deck, sb, out_card, in_card)
            names = (out_card["name"], in_card["name"])
            swaps.append((score(new_deck) - base_score, names, new_deck, new_sb))

    # Equal gains go to the first pair by name
    best = min(swaps, key=lambda s: (-s[0], s[1]), default=None)
    if best is None or best[0] <= 1e-9:
        return None
    _, names, new_deck, new_sb = best
    return new_deck, new_sb, names


def optimize_deck(
    base_deck,
    base_sb,
    archetype_key,
    colors,
    metrics,
    *,
    build_context: BuildContext | None = None,
):
    """Make the best score-improving swap, again and again until none improves.

    archetype_key and colors are the starting deck's. Shortlist spells by GIH
    win rate, falling back from archetype to All Decks. Imported decks keep
    their original Power scoring context. Simulate only the result for display.
    """
    total_cards = sum(c.get("count", 1) for c in base_deck)
    if total_cards != 40:
        return (
            base_deck,
            base_sb,
            None,
            f"Error: Deck must be exactly 40 cards to optimize (currently {total_cards}).",
        )

    # Only prices missing spells, which a one-for-one swap can't change
    pool_size = total_cards + sum(c.get("count", 1) for c in base_sb)

    def score(deck):
        if build_context is not None:
            # A suggested Soup can have three main colors. Keep the same
            # scoring rule for the original deck and every candidate swap.
            return build_context.score(deck, metrics)[0]
        spells = [c for c in deck if "Land" not in c.get("types", [])]
        # The two colors with the most pips are the main ones, as for the ratings
        active = active_deck_colors(mana_color_demand(spells))
        return calculate_holistic_score(
            deck, active, pool_size, metrics, splash_colors=active[2:]
        )[0]

    final_deck, final_sb, made = base_deck, base_sb, []
    # Every swap raises the score, so no deck comes up twice and this ends
    while swap := _best_swap(final_deck, final_sb, archetype_key, colors, score):
        final_deck, final_sb, names = swap
        made.append(names)
        # A swap can change the deck's colors, and with them the ratings used
        spells = [c for c in final_deck if "Land" not in c.get("types", [])]
        preferred = build_context.colors if build_context else ()
        colors = active_deck_colors(mana_color_demand(spells, preferred))
        archetype_key = (
            normalize_color_string("".join(colors[:2])) if colors else "All Decks"
        )

    if made:
        swaps = "; ".join(f"-{out_name}, +{in_name}" for out_name, in_name in made)
        note = f"Optimized: Power Up ({swaps})"
    elif not _rated_spells(final_deck, archetype_key):
        note = "Optimized: no main-deck spell has a win rate to compare"
    else:
        note = "None of the swaps checked improved the deck score."

    final_stats = simulate_deck(final_deck, iterations=10000)
    return final_deck, final_sb, final_stats, note


def sixteen_land_version(data, metrics):
    """A suggested 17-land deck with its best unused spell in place of a land.

    data is the deck as suggest_deck() describes it. Returns the new deck, or
    None if the deck doesn't have 17 lands or no rated spell in its main colors
    is left. Its nonbasic lands stay and its basics are dealt again.

    The deck score doesn't look at the number of lands, so it can't say which
    of the two decks is better. On 17Lands games the difference was too small to
    settle (experiments/2026-12-25-land-swap), so this is offered as a choice."""
    deck, context = data["deck_cards"], data["build_context"]
    lands = [c for c in deck if "Land" in c.get("types", [])]
    if sum(c.get("count", 1) for c in lands) != 17:
        return None
    main_colors = [c for c in context.colors if c not in context.splash]

    def rating(card):
        return get_card_rating(card, main_colors, metrics)

    unused = [
        c
        for c in data["sideboard_cards"]
        if "Land" not in c.get("types", [])
        and is_castable(c, main_colors, strict=True)
        and rating(c) > 0.0
    ]
    nonbasics = [c for c in lands if "Basic" not in c.get("types", [])]
    basics_needed = 16 - sum(c.get("count", 1) for c in nonbasics)
    if not unused or basics_needed < 0:
        return None

    added = max(unused, key=rating)
    spells = [dict(c) for c in deck if "Land" not in c.get("types", [])]
    for card in spells:
        if card["name"] == added["name"]:
            card["count"] = card.get("count", 1) + 1
            break
    else:
        spells.append({**added, "count": 1})
    basics = calculate_dynamic_mana_base(
        spells, nonbasics, list(context.colors), forced_count=basics_needed
    )
    return spells + nonbasics + stack_cards(basics)


# Suggest Deck shows at most this many decks, the 16-land one included, and none
# this far behind the first in Power but the Safe Core. On 2,274 17Lands pools a
# deck further behind rated above the first in 0.3% of cases, by a model of deck
# strength fit to game results.
MAX_DECKS = 5
MAX_POWER_BEHIND = 5.0


def suggest_deck(
    taken_cards,
    metrics,
    configuration,
    event_type="PremierDraft",
    progress_callback=None,
    dataset_name=None,
):
    sorted_decks = {}
    pool_size = len(taken_cards)
    is_bo3 = "Trad" in event_type

    playable_spells = [c for c in taken_cards if "Land" not in c.get("types", [])]
    if not playable_spells or len(playable_spells) < 15:
        return sorted_decks

    try:
        pool_sig = tuple(
            sorted([f"{c.get('name', '')}:{c.get('count', 1)}" for c in taken_cards])
        )
        cache_key = (event_type, dataset_name, len(taken_cards), pool_sig)

        if cache_key in GLOBAL_DECK_CACHE:
            if progress_callback:
                progress_callback({"status": "Loaded optimized decks from cache."})
            return GLOBAL_DECK_CACHE[cache_key]

        color_options = identify_top_pairs(taken_cards, metrics)
        all_variants, incomplete_variants = [], []
        seen_signatures = set()
        label_uses = {}
        simulated_cache = {}  # Cache to prevent random variance on identical decks

        def process_variant(variant_name, deck, sb, colors, arch_key, splash=()):
            if not deck:
                return
            spells = [c for c in deck if "Land" not in c.get("types", [])]
            spell_count = sum(c.get("count", 1) for c in spells)
            if spell_count < 15:
                return

            pips = mana_color_demand(spells, colors)
            active_colors = active_deck_colors(pips)

            # A deck's true color identity ignores incidental single pips from a
            # lone gold/hybrid card (e.g. one 5-color card adding a stray white
            # pip to a Golgari deck). Such a deck is still mechanically 2-color
            # and should qualify as a non-soupy "safe" option.
            identity_colors = [c for c in active_colors if pips.get(c, 0) >= 2]
            if not identity_colors:
                identity_colors = active_colors[:2] if active_colors else []

            if not active_colors:
                true_arch_key, true_variant_name = arch_key, variant_name
            else:
                if len(active_colors) == 1:
                    true_arch_key, true_variant_name = active_colors[0], "Consistent"
                elif len(active_colors) == 2:
                    if pips[active_colors[1]] <= 3:
                        true_arch_key, true_variant_name = (
                            active_colors[0],
                            f"Splash {active_colors[1]}",
                        )
                    else:
                        true_arch_key = "".join(
                            sorted(
                                active_colors[:2],
                                key=lambda x: constants.CARD_COLORS.index(x),
                            )
                        )
                        true_variant_name = "Consistent"
                else:
                    true_arch_key = "".join(
                        sorted(
                            active_colors[:2],
                            key=lambda x: constants.CARD_COLORS.index(x),
                        )
                    )
                    true_variant_name = (
                        "Good Stuff (Soup)"
                        if "Soup" in variant_name
                        else f"Splash {''.join(active_colors[2:])}"
                    )

            opt_deck, opt_sb, opt_note = deck, sb, ""

            # Generate a strict string signature of the 40-card deck
            deck_sig = "|".join(
                sorted([f"{c['name']}:{c.get('count', 1)}" for c in opt_deck])
            )

            build_context = BuildContext(tuple(colors), tuple(splash), pool_size)
            if deck_sig in simulated_cache:
                opt_stats, score, breakdown = simulated_cache[deck_sig]
            else:
                opt_stats = simulate_deck(opt_deck, iterations=10000)
                score, breakdown = build_context.score(opt_deck, metrics)
                simulated_cache[deck_sig] = (opt_stats, score, breakdown)

            sig = tuple(
                sorted([f"{c.get('name')}:{c.get('count', 1)}" for c in opt_deck])
            )
            if sig in seen_signatures:
                return
            seen_signatures.add(sig)

            variant_data = {
                "label_prefix": true_variant_name,
                "type": "Deck",
                "rating": score,
                "record": estimate_record(score, is_bo3),
                "deck_cards": opt_deck,
                "sideboard_cards": opt_sb,
                "build_context": build_context,
                "colors": active_colors,
                "identity_colors": identity_colors,
                "breakdown": breakdown,
                "stats": opt_stats,
                "optimization_note": opt_note,
            }

            full_label = f"{true_arch_key} {true_variant_name} [Est: {variant_data['record']}] (Power: {score:.0f})"
            # Labels are the keys of the result and of the window's dropdown.
            # Two different decks can read the same, so number the later ones:
            # the second would otherwise replace the first.
            label_uses[full_label] = label_uses.get(full_label, 0) + 1
            if label_uses[full_label] > 1:
                full_label = f"{full_label} #{label_uses[full_label]}"
            if "Incomplete Deck" not in breakdown:
                all_variants.append((full_label, variant_data))
            else:
                incomplete_variants.append((full_label, variant_data))
            if progress_callback:
                progress_callback(
                    {"variant_label": full_label, "variant_data": variant_data}
                )

        for main_colors in color_options:
            arch_key = normalize_color_string("".join(main_colors))
            if progress_callback:
                progress_callback({"status": f"Analyzing {arch_key} Archetypes..."})

            con_deck = build_variant_consistency(taken_cards, main_colors, metrics)
            process_variant(
                "Consistent",
                con_deck,
                get_sideboard(taken_cards, con_deck),
                main_colors,
                arch_key,
            )

            greedy_deck, splash_color = build_variant_greedy(
                taken_cards, main_colors, metrics
            )
            if greedy_deck:
                process_variant(
                    f"Splash {splash_color}",
                    greedy_deck,
                    get_sideboard(taken_cards, greedy_deck),
                    main_colors + [splash_color],
                    arch_key,
                    splash=[splash_color],
                )

        if progress_callback:
            progress_callback({"status": "Analyzing Domain / Soup..."})
        soup_deck, soup_colors = build_variant_soup(taken_cards, metrics)
        if soup_deck:
            soup_arch_key = (
                normalize_color_string("".join(soup_colors[:3]))
                if soup_colors
                else "All Decks"
            )
            process_variant(
                "Good Stuff (Soup)",
                soup_deck,
                get_sideboard(taken_cards, soup_deck),
                soup_colors[:3] if soup_colors else ["All Decks"],
                soup_arch_key,
            )

        # Incomplete (land-padded) variants are only worth showing when there
        # is almost nothing else to offer.
        if len(all_variants) >= 3:
            final_list = list(all_variants)
            # Always keep at least one non-soupy option: if none of the complete
            # decks is <=2 colors, retain the best <=2-color incomplete deck so
            # the user always has a single/dual-color suggestion (poor mana OK).
            if not any(len(deck_identity_colors(v[1])) <= 2 for v in final_list):
                two_color_incomplete = [
                    v
                    for v in incomplete_variants
                    if len(deck_identity_colors(v[1])) <= 2
                ]
                if two_color_incomplete:
                    final_list.append(
                        max(two_color_incomplete, key=lambda v: v[1]["rating"])
                    )
        else:
            final_list = all_variants + incomplete_variants
        if not final_list:
            return {}

        final_list.sort(key=lambda x: x[1]["rating"], reverse=True)
        best_score = final_list[0][1]["rating"]

        safe_idx = select_safe_deck_index(final_list)
        best_safe = final_list[safe_idx] if safe_idx >= 0 else None

        # Built from the first deck before Safe Core is labeled, so that label
        # stays on one deck.
        sixteen_lands = None
        top_label, top_data = final_list[0]
        deck = sixteen_land_version(top_data, metrics)
        if deck:
            spells = [c for c in deck if "Land" not in c.get("types", [])]
            score, breakdown = top_data["build_context"].score(deck, metrics)
            prefix = f"{top_data['label_prefix']}, 16 Lands"
            record = estimate_record(score, is_bo3)
            sixteen_lands = (
                f"{top_label.split(' ', 1)[0]} {prefix} [Est: {record}] (Power: {score:.0f})",
                {
                    **top_data,
                    "label_prefix": prefix,
                    "rating": score,
                    "record": record,
                    "deck_cards": deck,
                    "sideboard_cards": get_sideboard(taken_cards, deck),
                    "colors": active_deck_colors(
                        mana_color_demand(spells, top_data["build_context"].colors)
                    ),
                    "breakdown": breakdown,
                    "stats": simulate_deck(deck, iterations=10000),
                },
            )

        # The 16-land deck and the Safe Core have a place whatever else is shown.
        limit = MAX_DECKS - (1 if sixteen_lands else 0)
        filtered_list, accepted_signatures = [], []
        safe_to_come = best_safe is not None

        for label, data in final_list:
            is_best_safe = best_safe is not None and label == best_safe[0]
            sig = {}
            for c in data["deck_cards"]:
                sig[c["name"]] = sig.get(c["name"], 0) + c.get("count", 1)

            max_overlap = 0
            for acc_sig in accepted_signatures:
                overlap = sum(
                    min(count, acc_sig.get(name, 0)) for name, count in sig.items()
                )
                if overlap > max_overlap:
                    max_overlap = overlap

            if is_best_safe:
                safe_to_come = False
            elif filtered_list and (
                40 - max_overlap < 3
                or data["rating"] < best_score - MAX_POWER_BEHIND
                or len(filtered_list) >= limit - safe_to_come
            ):
                continue
            filtered_list.append((label, data))
            accepted_signatures.append(sig)

        final_list = filtered_list
        best_safe_idx = select_safe_deck_index(final_list)

        if best_safe_idx >= 0:
            actual_best_safe = final_list[best_safe_idx]

            old_label = actual_best_safe[0]
            new_label = old_label.replace("Consistent", "🛡️ Safe Core")
            if "🛡️" not in new_label:
                parts = new_label.split(" ", 1)
                new_label = (
                    f"{parts[0]} 🛡️ Safe Core {parts[1]}"
                    if len(parts) > 1
                    else f"🛡️ Safe Core {new_label}"
                )

            actual_best_safe[1]["label_prefix"] = actual_best_safe[1][
                "label_prefix"
            ].replace("Consistent", "Safe Core")
            updated_safe = (new_label, actual_best_safe[1])
            final_list[best_safe_idx] = updated_safe

        # Next to the deck it varies, whatever its score: the score can't
        # compare land counts.
        if sixteen_lands:
            final_list.insert(1, sixteen_lands)

        for label, data in final_list:
            sorted_decks[label] = data

        GLOBAL_DECK_CACHE[cache_key] = sorted_decks

    except Exception as e:
        logger.error(f"Deck builder failure: {e}", exc_info=True)
        return {}

    return sorted_decks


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
