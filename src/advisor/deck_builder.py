"""
src/advisor/deck_builder.py
AI Deck Suggester and Auto-Optimizer. Ranks and labels the builds of builds.py.
"""

import logging

from src.card_utils import stack_cards
from src.utils import normalize_color_string
from src.mana_cost import mana_color_demand
from src.advisor.builds import (
    CONSISTENT,
    SPLASH,
    BuildContext,
    active_deck_colors,
    draft_builds,
    single_copies,
)
from src.advisor.mana_base import is_castable, calculate_dynamic_mana_base
from src.advisor.deck_scorer import (
    get_card_rating,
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


def _variant_colors(spells, colors, arch_key, variant_name):
    """Derive the displayed archetype and Safe Core identity from this build's pips."""
    pips = mana_color_demand(spells, colors)
    active = active_deck_colors(pips)
    # Incidental single pips should not disqualify an otherwise two-color deck.
    identity = [c for c in active if pips[c] >= 2] or active[:2]
    if not active:
        return active, identity, arch_key, variant_name
    if len(active) == 1:
        return active, identity, active[0], "Consistent"
    if len(active) == 2 and pips[active[1]] <= 3:
        return active, identity, active[0], f"Splash {active[1]}"

    pair = normalize_color_string("".join(active[:2]))
    if len(active) == 2:
        variant_name = "Consistent"
    elif "Soup" in variant_name:
        variant_name = "Good Stuff (Soup)"
    else:
        variant_name = f"Splash {''.join(active[2:])}"
    return active, identity, pair, variant_name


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


def _rated_spells(cards, archetype_key):
    """The spells with a GIH win rate in the archetype or over all decks. The
    score leaves unrated spells out of its average, so one would look like an
    upgrade on any weak spell."""

    def rated(c):
        ratings = c.get("deck_colors", {})
        return any(
            float(ratings.get(key, {}).get("gihwr") or 0) > 0
            for key in (archetype_key, "All Decks")
        )

    return [c for c in cards if "Land" not in c.get("types", []) and rated(c)]


def _best_swap(deck, sb, archetype_key, colors, score):
    """The one-copy swap that raises the deck score most, as (deck, sideboard,
    (cut, added)). None if no swap raises it. Every rated spell in the deck is
    tried against every rated one in the sideboard that the colors can cast."""
    deck_spells = _rated_spells(deck, archetype_key)
    castable = [c for c in sb if is_castable(c, colors, strict=True)]
    side_spells = _rated_spells(castable, archetype_key)
    base_score = score(deck) if deck_spells and side_spells else 0.0
    swaps = []
    for out_card in deck_spells:
        for in_card in side_spells:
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

    archetype_key and colors are the starting deck's. Imported decks keep their
    original Power scoring context. Simulate only the result for display.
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
        note = "No one-spell swap improves the deck score."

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


def _build_name(build):
    """What a build is called before its cards are looked at."""
    if build.kind == SPLASH:
        return f"Splash {build.context.splash[0]}"
    return "Consistent" if build.kind == CONSISTENT else "Good Stuff (Soup)"


def _describe(deck, context, score, notes, name, pool, is_bo3):
    """(archetype, data) of a deck to suggest. data is what suggest_deck() returns
    for it; its colors and name come from the cards that made the deck."""
    spells = [c for c in deck if "Land" not in c.get("types", [])]
    main_colors = [c for c in context.colors if c not in context.splash]
    active, identity, archetype, name = _variant_colors(
        spells, context.colors, normalize_color_string("".join(main_colors)), name
    )
    return archetype, {
        "label_prefix": name,
        "type": "Deck",
        "rating": score,
        "record": estimate_record(score, is_bo3),
        "deck_cards": deck,
        "sideboard_cards": get_sideboard(pool, deck),
        "build_context": context,
        "colors": active,
        "identity_colors": identity,
        "breakdown": notes,
        "stats": simulate_deck(deck, iterations=10000),
        "optimization_note": "",
    }


def _label(archetype, data, number=1, safe=False):
    """A suggested deck's name in the window's dropdown. number tells apart decks
    that would otherwise read the same."""
    name = data["label_prefix"]
    if safe:
        name = "🛡️ Safe Core" + ("" if name == "Consistent" else f" {name}")
    label = f"{archetype} {name} [Est: {data['record']}] (Power: {data['rating']:.0f})"
    return label if number == 1 else f"{label} #{number}"


def suggest_deck(
    taken_cards,
    metrics,
    configuration,
    event_type="PremierDraft",
    progress_callback=None,
    dataset_name=None,
):
    sorted_decks = {}
    taken_cards = single_copies(taken_cards)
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

        all_variants, incomplete_variants = [], []
        seen_signatures = set()
        label_uses = {}
        named = {}  # label -> (archetype, number), to label the Safe Core
        status = None

        for build in draft_builds(taken_cards, metrics):
            if build.kind in (CONSISTENT, SPLASH):
                pair = [c for c in build.context.colors if c not in build.context.splash]
                analyzing = f"Analyzing {normalize_color_string(''.join(pair))} Archetypes..."
            else:
                analyzing = "Analyzing Domain / Soup..."
            if progress_callback and analyzing != status:
                progress_callback({"status": analyzing})
            status = analyzing

            spells = [c for c in build.main if "Land" not in c.get("types", [])]
            if sum(c.get("count", 1) for c in spells) < 15:
                continue
            sig = tuple(sorted(f"{c['name']}:{c.get('count', 1)}" for c in build.main))
            if sig in seen_signatures:
                continue
            seen_signatures.add(sig)

            archetype, variant_data = _describe(
                build.main, build.context, build.score, build.notes,
                _build_name(build), taken_cards, is_bo3,
            )
            # Labels are the keys of the result and of the window's dropdown.
            # Two different decks can read the same, so number the later ones:
            # the second would otherwise replace the first.
            label = _label(archetype, variant_data)
            label_uses[label] = number = label_uses.get(label, 0) + 1
            full_label = _label(archetype, variant_data, number)
            named[full_label] = archetype, number
            if "Incomplete Deck" not in build.notes:
                all_variants.append((full_label, variant_data))
            else:
                incomplete_variants.append((full_label, variant_data))
            if progress_callback:
                progress_callback(
                    {"variant_label": full_label, "variant_data": variant_data}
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
        _, top_data = final_list[0]
        deck = sixteen_land_version(top_data, metrics)
        if deck:
            context = top_data["build_context"]
            archetype, data = _describe(
                deck, context, *context.score(deck, metrics),
                top_data["label_prefix"], taken_cards, is_bo3,
            )
            data["label_prefix"] += ", 16 Lands"
            sixteen_lands = _label(archetype, data), data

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
            label, data = final_list[best_safe_idx]
            archetype, number = named[label]
            final_list[best_safe_idx] = _label(archetype, data, number, safe=True), data
            data["label_prefix"] = data["label_prefix"].replace("Consistent", "Safe Core")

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
