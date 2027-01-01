"""
src/card_utils.py
Leaf-level card helpers shared by card_logic and the advisor package.

This module must not import anything from src.card_logic or src.advisor:
card_logic re-exports the advisor modules, and the advisor modules need these
helpers, so keeping them here breaks the import cycle.
"""

import re
import statistics
from itertools import combinations
from src import constants


# A card taken one pick earlier on average ends up about 0.25 standard
# deviations of win rate better, and one taken 4.5th about average. Fitted on
# DSK, FIN, HOB and SOS (fork branch exp/early-ratings,
# experiments/2026-12-24-early-ratings).
ESTIMATE_SDS_PER_PICK = 0.25
ESTIMATE_AVERAGE_PICK = 4.5

# A pair's win rate for a card counts half once it has this many games in hand.
# Fitted on the same four sets.
PAIR_RATE_GAMES = 1000.0

# How much better a spell plays than its GIH win rate says, in points of that
# rate, by color and rarity. A common of no color is the zero point. Blue's
# rate is flattered by the players who draft it, and a rare's held back. These
# are HALF of what 19 sets say drawing the card did to the odds of winning: in
# drafts of the same sets half gained, and the full amounts were not shown to
# (fork branch exp/combined-version, experiments/2026-12-31-combined-version).
COLOR_CORRECTIONS = {"W": 0.35, "U": 0.08, "B": 0.28, "R": 0.59, "G": 0.39}
GOLD_CORRECTION = 0.45
RARITY_CORRECTIONS = {"uncommon": 0.18, "rare": 0.93, "mythic": 0.93}

# A color pair needs this many games in hand, over all its spells, for its
# average to mean anything.
PAIR_FIT_LEAST_GAMES = 200


def add_win_rate_estimates(card_ratings: dict) -> None:
    """Estimate a win rate for the cards 17Lands doesn't rate yet, in place.

    17Lands hides a card's win rate until it has 500 games in hand, so in a
    set's first days most cards have none. Their average pick is already
    known. The estimate gets a field of its own, so what the app shows as a
    17Lands win rate stays one.
    """
    all_decks, gihwr = constants.FILTER_OPTION_ALL_DECKS, constants.DATA_FIELD_GIHWR
    rates = {}
    for card in card_ratings.values():
        rate = card.get(constants.DATA_FIELD_DECK_COLORS, {}).get(all_decks, {}).get(gihwr)
        if rate:
            rates[card.get(constants.DATA_FIELD_NAME)] = rate
    if len(rates) < 2:
        return
    mean, spread = statistics.fmean(rates.values()), statistics.pstdev(rates.values())
    for card in card_ratings.values():
        stats = card.get(constants.DATA_FIELD_DECK_COLORS, {}).get(all_decks, {})
        pick = stats.get(constants.DATA_FIELD_ATA)
        if stats.get(gihwr) or not pick or "Basic" in card.get("types", []):
            continue
        sds = ESTIMATE_SDS_PER_PICK * (ESTIMATE_AVERAGE_PICK - pick)
        stats[constants.DATA_FIELD_GIHWR_ESTIMATE] = round(mean + spread * sds, 2)


def _spell_average(rows, minimum_games=1):
    """Weight each spell once. 17Lands repeats the same games for each printing."""
    samples = {}
    for name, _, value, games in rows:
        samples.setdefault(name, (value, games))
    total = sum(games for _, games in samples.values())
    if total < minimum_games:
        return None
    return sum(value * games for value, games in samples.values()) / total


def add_win_rate_corrections(card_ratings: dict) -> None:
    """Store how far each rated spell's win rates move for its color and rarity.

    The average spell, by games in hand, doesn't move, so spells keep their
    place against lands. Lands, and cards without a win rate of their own, get
    no correction: an estimate comes from the average pick, which already
    favors rares.
    """
    moves = []
    for card_id, card in card_ratings.items():
        stats = card.get(constants.DATA_FIELD_DECK_COLORS, {}).get(
            constants.FILTER_OPTION_ALL_DECKS, {}
        )
        stats.pop(constants.DATA_FIELD_GIHWR_CORRECTION, None)
        types = card.get(constants.DATA_FIELD_TYPES) or []
        games = _games_in_hand(stats)
        if not stats.get(constants.DATA_FIELD_GIHWR) or not games or "Land" in types:
            continue
        colors = card.get(constants.DATA_FIELD_COLORS) or []
        move = RARITY_CORRECTIONS.get(card.get(constants.DATA_FIELD_RARITY), 0.0)
        if len(colors) > 1:
            move += GOLD_CORRECTION
        elif colors:
            move += COLOR_CORRECTIONS.get(colors[0], 0.0)
        name = card.get(constants.DATA_FIELD_NAME) or card_id
        moves.append((name, stats, move, games))
    mean = _spell_average(moves)
    if mean is None:
        return
    for _, stats, move, _ in moves:
        stats[constants.DATA_FIELD_GIHWR_CORRECTION] = move - mean


def add_pair_fits(card_ratings: dict) -> None:
    """Store how well each spell fits each color pair, in points of GIH win rate.

    That is the spell's rate in the pair less its overall rate, less the pair's
    average of the same difference by games in hand. So a strong pair lifts no
    card. Few games pull it to zero, as in pair_win_rate().
    """
    spells = [
        (card.get(constants.DATA_FIELD_NAME) or card_id, card.get(constants.DATA_FIELD_DECK_COLORS, {}))
        for card_id, card in card_ratings.items()
        if constants.CARD_TYPE_LAND not in (card.get(constants.DATA_FIELD_TYPES) or [])
    ]
    for pair in map("".join, combinations(constants.CARD_COLORS, 2)):
        rows = []
        for name, ratings in spells:
            stats = ratings.get(pair, {})
            stats.pop(constants.DATA_FIELD_PAIR_FIT, None)
            rate = stats.get(constants.DATA_FIELD_GIHWR)
            overall = ratings.get(constants.FILTER_OPTION_ALL_DECKS, {}).get(
                constants.DATA_FIELD_GIHWR
            )
            games = _games_in_hand(stats)
            if rate and overall and games:
                rows.append((name, stats, rate - overall, games))
        average = _spell_average(rows, PAIR_FIT_LEAST_GAMES)
        if average is None:
            continue
        for _, stats, edge, games in rows:
            stats[constants.DATA_FIELD_PAIR_FIT] = (
                games / (games + PAIR_RATE_GAMES) * (edge - average)
            )


def _games_in_hand(stats: dict):
    """Older datasets keep the count under "gih" instead of "samples"."""
    games = stats.get("samples")
    return stats.get(constants.DATA_FIELD_GIH) if games is None else games


def pair_fit(card: dict, colors: str) -> float:
    """The card's fit to a color pair (add_pair_fits), or 0 if it has none."""
    stats = card.get(constants.DATA_FIELD_DECK_COLORS, {}).get(colors, {})
    return stats.get(constants.DATA_FIELD_PAIR_FIT, 0.0)


def overall_win_rate(card: dict) -> float:
    """The card's GIH win rate over all decks, corrected for its color and
    rarity, or the estimate of it while 17Lands shows none, or 0. For scoring;
    show users the 17Lands field."""
    stats = card.get(constants.DATA_FIELD_DECK_COLORS, {}).get(
        constants.FILTER_OPTION_ALL_DECKS, {}
    )
    rate = stats.get(constants.DATA_FIELD_GIHWR)
    if rate:
        return round(rate + stats.get(constants.DATA_FIELD_GIHWR_CORRECTION, 0.0), 2)
    return float(stats.get(constants.DATA_FIELD_GIHWR_ESTIMATE) or 0.0)


def pair_win_rate(card: dict, colors: str) -> float:
    """The card's GIH win rate in decks of a color pair, or 0 if it has none.

    With few games behind it a pair's rate is mostly luck, so it counts
    n / (n + PAIR_RATE_GAMES) for n games in hand, and the card's overall rate
    counts for the rest. Both carry the card's correction for color and rarity.
    For scoring; show users the 17Lands field.
    """
    ratings = card.get(constants.DATA_FIELD_DECK_COLORS, {})
    stats = ratings.get(colors, {})
    rate = float(stats.get(constants.DATA_FIELD_GIHWR) or 0.0)
    if rate:
        rate += ratings.get(constants.FILTER_OPTION_ALL_DECKS, {}).get(
            constants.DATA_FIELD_GIHWR_CORRECTION, 0.0
        )
    overall = overall_win_rate(card)
    games = _games_in_hand(stats)
    if not rate or not overall or games is None:
        return rate
    weight = games / (games + PAIR_RATE_GAMES)
    return round(overall + weight * (rate - overall), 2)


def get_functional_cmc(card: dict) -> int:
    """
    Determines the practical mana cost of a card by checking for cost-reduction
    mechanics, alternate casting costs (Disguise/Morph/Evoke), and channel abilities.
    Prevents expensive but highly playable cards from being falsely penalized as 'clunky'.
    """
    try:
        raw_cmc = int(card.get("cmc", 0))
        text = str(card.get("oracle_text", card.get("text", ""))).lower()

        if not text:
            return raw_cmc

        if "landcycling" in text or "bloodrush" in text:
            return min(raw_cmc, 2)

        # Mechanics that let you play the card face down for 3
        if "disguise {" in text or "morph {" in text or "face down as a 2/2" in text:
            return min(raw_cmc, 3)

        # Channel abilities (act as spells)
        if "channel \u2014" in text or "channel —" in text or "channel -" in text:
            return min(raw_cmc, 2)

        # Generic cost reduction: e.g., "costs {3} less", "costs {1} and {U} less", "costs 2 less"
        reduction_match = re.search(r"costs?\s+(.*?)\s+less", text)
        if reduction_match:
            try:
                cost_str = reduction_match.group(1)
                blocks = re.findall(r"\{(.*?)\}", cost_str)
                total_reduction = 0

                if not blocks:
                    # e.g. "costs 2 less"
                    digits = re.findall(r"\d+", cost_str)
                    if digits:
                        total_reduction = sum(int(d) for d in digits)
                else:
                    # e.g. "costs {1} and {U} less"
                    for b in blocks:
                        if b.isdigit():
                            total_reduction += int(b)
                        else:
                            total_reduction += 1

                if total_reduction > 0:
                    return max(1, raw_cmc - total_reduction)
            except (ValueError, TypeError):
                pass

        # Alternate cost keywords that typically mean it's castable for much cheaper
        alt_keywords = [
            "evoke {",
            "prototype {",
            "spectacle {",
            "surge {",
            "cleave {",
            "blitz {",
            "prowl {",
            "madness {",
            "miracle {",
            "convoke",
            "affinity for",
            "improvise",
            "spree",
            "sneak {",
        ]
        if raw_cmc > 3 and any(kw in text for kw in alt_keywords):
            # Generically treat these as 2 mana cheaper for curve/simulation purposes
            return max(2, raw_cmc - 2)

        return raw_cmc
    except Exception:
        return 0


def stack_cards(cards):
    """One entry per card name, with "count" saying how many copies there are.

    Entries are shallow copies: "count" is theirs to change, but nested values
    such as "deck_colors" are shared with the input and must not be edited."""
    stacked = {}
    for c in cards:
        name = c.get(constants.DATA_FIELD_NAME, "Unknown")
        if name not in stacked:
            # A deep copy would also copy every archetype's statistics, which
            # made up most of the time the advisor took to score a pack.
            stacked[name] = {**c, "count": 1}
        else:
            stacked[name]["count"] += 1
    return list(stacked.values())
