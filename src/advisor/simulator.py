"""Approximate early-turn deck castability with lands and non-land mana sources.

Known limitations:
- Mana available only via a separately cast prepared spell, such as
  Konstrari Improviser's ability, is not modeled.
- Fetches and lands that require choosing a color are evaluated independently
  for each spell. Tapped entry and changes to later draws are not modeled.
- Limits on what a land's mana may be spent on are ignored.
- A land whose colored mana costs extra mana ("{1}, {T}: Add one mana of any
  color") counts as colorless, even when ramp could pay for it.
"""

import re
from typing import NamedTuple

import numpy as np
from numba import njit

from src import constants

# Mana Bitmask Mapping
COLOR_BITS = {"W": 1, "U": 2, "B": 4, "R": 8, "G": 16}
ANY_COLOR = 31  # W|U|B|R|G

# A deck needs at least DECK_SIZE cards; a larger one is simulated whole.
# The other two are fixed widths so the arrays fit the numba kernel.
DECK_SIZE = 40
MAX_PIPS = 8  # colored pips tracked per card (more only occurs on 8+ drops)
MAX_SOURCES = 16  # fetch lands seen by turn 4 cannot exceed 7 + 3 = 10

PIP_PATTERN = re.compile(r"\{(.*?)\}")
ANY_COLOR_PATTERN = re.compile(r"\bany (?:one |combination of )?colors?\b")

BASIC_TYPE_BITS = {
    "plains": COLOR_BITS["W"],
    "island": COLOR_BITS["U"],
    "swamp": COLOR_BITS["B"],
    "mountain": COLOR_BITS["R"],
    "forest": COLOR_BITS["G"],
}
# A Swamp can match either "a Swamp" or "a basic Swamp". A typed dual can
# only match the first. Wastes matches "a basic land" but no named type.
BASIC_SHIFT = 5
ANY_BASIC = 1 << 10
# "..., Sacrifice this land: Search your library for a basic land card, put it
# onto the battlefield tapped". Groups: what comes before, and what it finds.
FETCH_PATTERN = re.compile(
    r"^(.*?)search your library for ([^.\n]*?)\bcards?\b[^.\n]*onto the battlefield",
    re.MULTILINE,
)


class DeckArrays(NamedTuple):
    is_land: np.ndarray  # bool[n]
    is_ramp: np.ndarray  # bool[n] non-land mana sources (rocks, dorks, treasure)
    is_filter: np.ndarray  # bool[n] mana filters: fix colors, add no mana
    is_removal: np.ndarray  # bool[n]
    costs: np.ndarray  # int8[n] printed mana value used for castability
    mana_produced: np.ndarray  # int32[n] color mask produced by lands/ramp/filters
    pips: np.ndarray  # int32[n, MAX_PIPS] colored pips, each a mask of options
    pip_count: np.ndarray  # int8[n] number of colored pips used in `pips`
    generic: np.ndarray  # int8[n] generic portion of the cost
    land_types: np.ndarray  # land search criteria each card matches
    fetch_types: np.ndarray  # target criteria of each free land search
    direct_mana: np.ndarray  # land's own tap ability, -1 for fetch-only


def parse_mana_cost(mana_cost, fallback_cmc=0):
    """
    Splits a printed mana cost into (colored_pips, generic).

    colored_pips is a list of bitmasks; each pip may be paid by any color in
    its mask ({G/U} -> G|U, {G/P} -> G). Numbers add to generic, {2/W}
    counts as 2 generic, {C} and {S} count as generic and {X} counts as 0, so
    the total always matches the printed mana value. Only the front face of
    split / modal costs is used. A card without a mana_cost string falls back
    to `fallback_cmc` generic mana.
    """
    cost = str(mana_cost or "").split("//")[0]
    symbols = PIP_PATTERN.findall(cost)
    if not symbols:
        try:
            return [], max(0, int(fallback_cmc or 0))
        except (TypeError, ValueError):
            return [], 0

    colored, generic = [], 0
    for sym in symbols:
        sym = sym.upper()
        if sym.isdigit():
            generic += int(sym)
            continue
        # Monocolored hybrid {2/W}: count it at its mana value (2 generic)
        digits = [opt for opt in sym.split("/") if opt.isdigit()]
        if digits:
            generic += int(digits[0])
            continue
        mask = 0
        for opt in sym.split("/"):
            mask |= COLOR_BITS.get(opt, 0)
        if mask:
            colored.append(mask)
        elif sym in ("C", "S"):
            generic += 1
        # X, Y, Z and unknown symbols contribute nothing to the mana value
    return colored, generic


MANA_WORDS = {"one": 1, "two": 2, "three": 3, "four": 4, "five": 5}


def _mana_spent(cost):
    """The mana in an activation cost such as "{1}{g}, {t}" (lowercase)."""
    paid = 0
    for sym in PIP_PATTERN.findall(cost):
        if sym.isdigit():
            paid += int(sym)
        # Energy is a counter cost, not mana spent on activation.
        elif sym not in ("t", "q", "x", "e"):
            paid += 1
    return paid


def _mana_abilities(text):
    """Yields (mana spent, mana made, output text) for each "cost: Add ..."
    ability, or a bare "Add ..." with no cost. `text` must be lowercase."""
    for ability in re.split(r"[.\n]", text):
        match = re.match(r"(?:(.*?):\s*)?add\b(.*)", ability)
        if not match:
            continue
        cost, output = match.group(1) or "", match.group(2)

        # "Add {R} or {G}" makes one mana; take the largest alternative
        made = max(
            len(PIP_PATTERN.findall(option))
            for option in re.split(r",\s*(?:or\s+)?|\s+or\s+", output)
        )
        if not made:
            word = re.search(r"\b(\w+) mana\b", output)
            made = MANA_WORDS.get(word.group(1), 1) if word else 1
        yield _mana_spent(cost), made, output


def _mana_ability_balance(text):
    """
    Compares the mana each "cost: Add ..." ability spends with the mana it
    makes. Returns (net_gain, filter): whether any ability makes more mana
    than it costs (Sol Ring, Signets, "{T}: Add {G}"), and whether any ability
    costs mana and makes no more than it costs (Prophetic Prism's
    "{1}, {T}: Add one mana of any color"). `text` must be lowercase.
    """
    net_gain = has_filter = False
    for paid, made, _ in _mana_abilities(text):
        if made > paid:
            net_gain = True
        elif paid:
            has_filter = True
    return net_gain, has_filter


def _symbol_mask(text):
    """The colors of every mana symbol in `text`, as one mask."""
    mask = 0
    for symbol in PIP_PATTERN.findall(text):
        for color in symbol.upper().split("/"):
            mask |= COLOR_BITS.get(color, 0)
    return mask


def _color_mask(card):
    mask = 0
    for color in card.get("colors", []):
        mask |= COLOR_BITS.get(color, 0)
    return mask


def _is_basic(card):
    return "Basic" in card.get("types", []) or card.get("name") in constants.BASIC_LANDS


def _land_types(card):
    subtypes = {name.lower() for name in card.get("subtypes") or ()}
    basic = _is_basic(card)
    if basic:
        # Basics generated by Auto Lands have no subtypes.
        subtypes.add(card.get("name", "").lower().removeprefix("snow-covered "))
    types = sum(bit for name, bit in BASIC_TYPE_BITS.items() if name in subtypes)
    if basic:
        return types | (types << BASIC_SHIFT) | ANY_BASIC
    return types


def _land_abilities(card, text):
    """Return the land's direct mana and what it can fetch without paying mana."""
    mask, has_ability = 0, False
    for paid, made, output in _mana_abilities(text):
        has_ability = True
        if made <= paid:
            continue
        if ANY_COLOR_PATTERN.search(output) or "chosen color" in output:
            return ANY_COLOR, 0
        mask |= _symbol_mask(output)

    if "choose a basic land type" in text:
        return ANY_COLOR, 0

    fetch = 0
    for before, found in FETCH_PATTERN.findall(text):
        if _mana_spent(before):
            continue
        types = sum(bit for name, bit in BASIC_TYPE_BITS.items() if name in found)
        if types:
            fetch |= types << BASIC_SHIFT if "basic" in found else types
        elif "basic land" in found:
            fetch |= ANY_BASIC
    if not has_ability:
        mask = -1 if fetch else _color_mask(card)
    return mask, fetch


def _parse_deck_to_arrays(deck_list):
    """Converts the deck from slow Python dicts to fast NumPy arrays."""
    flat_deck = []
    for c in deck_list:
        flat_deck.extend([c] * int(c.get("count", 1)))

    if len(flat_deck) < DECK_SIZE:
        return None

    n = len(flat_deck)
    is_land = np.zeros(n, dtype=np.bool_)
    is_ramp = np.zeros(n, dtype=np.bool_)
    is_filter = np.zeros(n, dtype=np.bool_)
    is_removal = np.zeros(n, dtype=np.bool_)
    costs = np.zeros(n, dtype=np.int8)
    mana_produced = np.zeros(n, dtype=np.int32)
    pips = np.zeros((n, MAX_PIPS), dtype=np.int32)
    pip_count = np.zeros(n, dtype=np.int8)
    generic = np.zeros(n, dtype=np.int8)

    land_types = np.zeros(n, dtype=np.int32)
    fetch_types = np.zeros(n, dtype=np.int32)
    direct_mana = np.zeros(n, dtype=np.int32)

    for i, c in enumerate(flat_deck):
        types = c.get("types", [])
        tags = c.get("tags", [])
        text = str(c.get("oracle_text", c.get("text", ""))).lower()
        any_color = ANY_COLOR_PATTERN.search(text) is not None

        is_land[i] = "Land" in types
        # Mana filters (Prophetic Prism, Chromatic Star) only convert mana:
        # they fix colors but add no source. A card with any net-gain mana
        # ability or a treasure ability stays ramp.
        net_gain, filters = _mana_ability_balance(text)
        is_filter[i] = (
            filters and not net_gain and "treasure" not in text and not is_land[i]
        )
        is_ramp[i] = (
            ("fixing_ramp" in tags or any_color or "treasure" in text)
            and not is_land[i]
            and not is_filter[i]
        )
        is_removal[i] = "removal" in tags

        # Calculate produced mana bitmask
        if is_land[i]:
            land_types[i] = _land_types(c)
            direct_mana[i], fetch_types[i] = _land_abilities(c, text)
            mana_produced[i] = max(0, direct_mana[i])
        elif is_ramp[i] or is_filter[i]:
            if any_color or "treasure" in text:
                mana_produced[i] = ANY_COLOR
            else:
                # Read production clauses, excluding symbols in activation costs.
                clauses = " ".join(re.findall(r"\badd\b([^.;\n]*)", text))
                if PIP_PATTERN.search(clauses):
                    mana_produced[i] = _symbol_mask(clauses)
                else:
                    mana_produced[i] = _color_mask(c)

        # Printed cost (castability deliberately ignores cycling / alt costs)
        if not is_land[i]:
            colored, gen = parse_mana_cost(c.get("mana_cost", ""), c.get("cmc", 0))
            total = len(colored) + gen
            # Pips beyond MAX_PIPS (8+ colored pips) are treated as generic
            colored = colored[:MAX_PIPS]
            for p, mask in enumerate(colored):
                pips[i, p] = mask
            pip_count[i] = len(colored)
            generic[i] = min(total - len(colored), 100)
            costs[i] = min(total, 100)

    # This profile shows all possible colors. The kernel narrows it to
    # distinct targets still in the library when the spell is cast.
    for i in np.flatnonzero(fetch_types):
        targets = (land_types & fetch_types[i] != 0) & (direct_mana >= 0)
        mana_produced[i] |= np.bitwise_or.reduce(direct_mana[targets], initial=0)

    return DeckArrays(
        is_land,
        is_ramp,
        is_filter,
        is_removal,
        costs,
        mana_produced,
        pips,
        pip_count,
        generic,
        land_types,
        fetch_types,
        direct_mana,
    )


@njit(cache=True)
def _add_source(cover, mask):
    """Slot 0 counts mana sources, slot u those able to make any color in u."""
    if mask < 0:
        return
    cover[0] += 1
    for u in range(1, 32):
        if mask & u:
            cover[u] += 1


@njit(cache=True)
def _add_fetches(deck, order, start, seen, fetches, count, cover):
    """How many drawn fetches can produce each color combination?

    For any subset of fetches, only their own tap abilities and distinct legal
    targets can supply that subset. Each other fetch adds at most one. The
    tightest such bound gives the maximum matching (Hall's theorem), so two
    fetches can never spend the same target, even a dual, on different pips.
    """
    # A lone fetch has no competition for targets. Union the remaining colors
    # directly, leaving the mask at -1 if the fetch has no way to make mana.
    if count == 1:
        idx = fetches[0]
        mask = deck.direct_mana[idx]
        types = deck.fetch_types[idx]
        for j in range(len(order)):
            if start <= j < start + seen:
                continue
            target = order[j]
            if types & deck.land_types[target] and deck.direct_mana[target] >= 0:
                mask = max(0, mask) | deck.direct_mana[target]
        _add_source(cover, mask)
        return

    best = np.full(32, count, dtype=np.int32)
    bound = np.empty(32, dtype=np.int32)
    for subset in range(1, 1 << count):
        types = 0
        bound.fill(0)
        for i in range(count):
            if subset & (1 << i):
                idx = fetches[i]
                types |= deck.fetch_types[idx]
                _add_source(bound, deck.direct_mana[idx])
            else:
                _add_source(bound, ANY_COLOR)

        # Earlier mulligan hands are back in the library. Only exclude the
        # kept hand and its draws, including the current turn's draw.
        for j in range(len(order)):
            if start <= j < start + seen:
                continue
            idx = order[j]
            if types & deck.land_types[idx]:
                _add_source(bound, deck.direct_mana[idx])

        for u in range(32):
            best[u] = min(best[u], bound[u])

    for u in range(32):
        cover[u] += best[u]


@njit(cache=True)
def _land_cover(deck, order, start, seen, land_draws, fetches, cover):
    cover.fill(0)
    count = 0
    for j in range(start, start + land_draws):
        idx = order[j]
        if deck.fetch_types[idx]:
            fetches[count] = idx
            count += 1
        elif deck.is_land[idx]:
            _add_source(cover, deck.mana_produced[idx])
    if count:
        _add_fetches(deck, order, start, seen, fetches, count, cover)


@njit(cache=True)
def _can_pay(card, deck, n_src, cover):
    """
    True if the card's cost can be paid by n_src distinct mana sources.

    Every pip needs its own source. The colored pips must be matched to
    distinct sources that can make one of their colors; by Hall's theorem that
    is possible iff every subset S of pips is covered by at least |S| sources
    that produce a color in the union of S's masks. Generic pips then take any
    of the remaining sources.
    """
    k = deck.pip_count[card]
    if k + deck.generic[card] > n_src:
        return False
    for subset in range(1, 1 << k):
        union = 0
        size = 0
        for p in range(k):
            if subset & (1 << p):
                union |= deck.pips[card, p]
                size += 1
        if cover[union] < size:
            return False
    return True


@njit(cache=True, inline="always")
def _collect_sources(deck, order, start, seen, turn, fetches, previous, cover):
    """Fill the color cover and return usable mana, capped at one land per turn.

    A ramp spell must be individually payable from the previous turn's lands.
    Ramp cards share a scalar budget spent greedily in deck order, without
    reserving colors across payments or modeling earlier ramp chains. Filters
    add a color option but no extra mana.
    """
    _land_cover(deck, order, start, seen, seen, fetches, cover)
    usable = min(cover[0], turn)
    remaining = -1
    for j in range(start, start + seen - 1):
        idx = order[j]
        if (deck.is_ramp[idx] or deck.is_filter[idx]) and deck.costs[idx] < turn:
            if remaining < 0:
                _land_cover(deck, order, start, seen, seen - 1, fetches, previous)
                remaining = min(previous[0], turn - 1)
            if _can_pay(idx, deck, remaining, previous):
                _add_source(cover, deck.mana_produced[idx])
                if deck.is_ramp[idx]:
                    usable += 1
                remaining -= deck.costs[idx]
    return usable


@njit(cache=True)
def _castable_on_turn(deck, order, start, seen, turn, fetches, previous, cover):
    """Return whether a spell of this turn's mana value is drawn and castable."""
    usable = -1
    for j in range(start, start + seen):
        idx = order[j]
        if not deck.is_land[idx] and deck.costs[idx] == turn:
            if usable < 0:
                usable = _collect_sources(
                    deck, order, start, seen, turn, fetches, previous, cover
                )
                if usable < turn:
                    return True, False
            if _can_pay(idx, deck, usable, cover):
                return True, True
    return usable >= 0, False


@njit(cache=True)
def _run_fast_monte_carlo(deck, iterations, seed=0):
    is_land, is_removal = deck.is_land, deck.is_removal
    np.random.seed(seed)
    mulligans = 0
    screw_t3 = 0
    screw_t4 = 0
    flood_t5 = 0
    cast_t2 = 0
    cast_t3 = 0
    cast_t4 = 0
    curve_out = 0
    removal_t4 = 0
    color_screw_t3 = 0
    total_kept_cards = 0

    deck_indices = np.arange(is_land.shape[0])
    fetches = np.empty(MAX_SOURCES, dtype=np.int32)
    previous = np.empty(32, dtype=np.int32)
    cover = np.zeros(32, dtype=np.int32)

    for _ in range(iterations):
        np.random.shuffle(deck_indices)

        mull_count = 0
        hand_idx = deck_indices[0:7]
        lands_in_hand = np.sum(is_land[hand_idx])

        if lands_in_hand < 2 or lands_in_hand > 5:
            mull_count = 1
            hand_idx = deck_indices[7:14]
            lands_in_hand = np.sum(is_land[hand_idx])
            if lands_in_hand < 2 or lands_in_hand > 4:
                mull_count = 2

        kept_size = 7 - mull_count
        total_kept_cards += kept_size
        if mull_count > 0:
            mulligans += 1

        start_ptr = mull_count * 7

        # Turn 3 & 4 & 5 States (on the play: one draw per turn from turn 2)
        t3_idx = deck_indices[start_ptr : start_ptr + kept_size + 2]
        t3_lands = np.sum(is_land[t3_idx])
        if t3_lands < 3:
            screw_t3 += 1

        t4_idx = deck_indices[start_ptr : start_ptr + kept_size + 3]
        if np.sum(is_land[t4_idx]) < 4:
            screw_t4 += 1
        if np.any(is_removal[t4_idx]):
            removal_t4 += 1

        t5_idx = deck_indices[start_ptr : start_ptr + kept_size + 4]
        if np.sum(is_land[t5_idx]) >= 6:
            flood_t5 += 1

        # Castability: each pip needs its own source of a matching color
        _, c2 = _castable_on_turn(
            deck, deck_indices, start_ptr, kept_size + 1, 2, fetches, previous, cover
        )
        has_3_drop, c3 = _castable_on_turn(
            deck, deck_indices, start_ptr, kept_size + 2, 3, fetches, previous, cover
        )
        _, c4 = _castable_on_turn(
            deck, deck_indices, start_ptr, kept_size + 3, 4, fetches, previous, cover
        )

        # Color screw: enough lands and a 3-drop in hand, but none castable
        if t3_lands >= 3 and has_3_drop and not c3:
            color_screw_t3 += 1

        if c2:
            cast_t2 += 1
        if c3:
            cast_t3 += 1
        if c4:
            cast_t4 += 1
        if c2 and c3 and c4:
            curve_out += 1

    return (
        mulligans,
        screw_t3,
        screw_t4,
        flood_t5,
        cast_t2,
        cast_t3,
        cast_t4,
        curve_out,
        removal_t4,
        color_screw_t3,
        total_kept_cards,
    )


def _canonical_order(arrays):
    """Sorts the cards by their simulation profile, so list order and card
    names don't change which random draws each card receives."""
    keys = [arrays.pips[:, p] for p in range(MAX_PIPS - 1, -1, -1)]
    keys += [
        arrays.direct_mana,
        arrays.land_types,
        arrays.fetch_types,
        arrays.generic,
        arrays.pip_count,
        arrays.mana_produced,
        arrays.costs,
        arrays.is_removal,
        arrays.is_filter,
        arrays.is_ramp,
        arrays.is_land,
    ]
    order = np.lexsort(keys)
    return DeckArrays(*(a[order] for a in arrays))


def simulate_deck(deck_list, iterations=10000, seed=0):
    """
    Every deck uses the same fixed seed (Common Random Numbers): a deck always
    gets the same results, and deck-to-deck comparisons share one random
    stream. Cards are put in a canonical order first, so decks with the same
    simulation profile get identical results whatever their order or names.
    """
    arrays = _parse_deck_to_arrays(deck_list)
    if not arrays:
        return None

    results = _run_fast_monte_carlo(_canonical_order(arrays), iterations, seed)

    return {
        "mulligans": (results[0] / iterations) * 100.0,
        "screw_t3": (results[1] / iterations) * 100.0,
        "screw_t4": (results[2] / iterations) * 100.0,
        "flood_t5": (results[3] / iterations) * 100.0,
        "cast_t2": (results[4] / iterations) * 100.0,
        "cast_t3": (results[5] / iterations) * 100.0,
        "cast_t4": (results[6] / iterations) * 100.0,
        "curve_out": (results[7] / iterations) * 100.0,
        "removal_t4": (results[8] / iterations) * 100.0,
        "color_screw_t3": (results[9] / iterations) * 100.0,
        "avg_hand_size": results[10] / iterations,
    }
