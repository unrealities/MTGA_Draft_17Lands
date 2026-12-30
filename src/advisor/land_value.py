"""
src/advisor/land_value.py
Strong lands: what a nonbasic land adds to a deck of one or two colors beyond an
ordinary dual.

The deck score can't see nonbasic lands in these decks. Their worth was measured
from 12.2 million 17Lands games in 17 sets, by comparing games where the same deck
happened to draw more or fewer of them in place of basics (fork branch
exp/land-value, experiments/2026-12-26-land-value). Most add about 0.2 win-rate
points, too little to give up a spell for, so only what a land adds beyond that
counts (branch exp/land-bonus, experiments/2026-12-26-land-bonus).
"""

import re

from src import constants

# (win-rate points a copy adds on average, points for each point of IWD, average
# IWD), by how many of the deck's colors the land makes.
LAND_POINTS = {
    0: (0.222, 0.251, 0.38),
    1: (0.279, 0.215, 0.96),
    2: (0.177, 0.114, 0.74),
}
ORDINARY_LAND_POINTS = 0.20

_BASIC_TYPES = {"Plains": "W", "Island": "U", "Swamp": "B", "Mountain": "R", "Forest": "G"}


def strong_land_points(card, colors):
    """Win-rate points a copy adds to a deck of these colors beyond an ordinary
    nonbasic land: 0 for ordinary lands, basics and spells. colors are the ones the
    deck's spells ask for."""
    types = card.get("types", [])
    if (
        "Land" not in types
        or "Basic" in types
        or card.get("name") in constants.BASIC_LANDS
        or card.get("mana_cost")  # a spell with a land on its back
    ):
        return 0.0
    makes, fetches = _land_colors(card)
    useful = makes & set(colors)
    if fetches:
        return 0.0  # lands that fetch a basic add 0.13 points whatever their IWD
    if makes and not useful:
        return 0.0  # its colors are of no use here; a colorless land has none to waste
    if len(colors) < 2:
        useful = makes  # a dual counts as a dual in a deck of one of its colors
    average, slope, usual_iwd = LAND_POINTS[min(len(useful), 2)]
    stats = card.get("deck_colors", {}).get("All Decks", {})
    iwd = stats.get(constants.DATA_FIELD_IWD)
    if stats.get(constants.DATA_FIELD_GIHWR) and iwd is not None:
        average += slope * (float(iwd) - usual_iwd)
    return max(0.0, average - ORDINARY_LAND_POINTS)


def _land_colors(card):
    """(the colors a land makes or fetches, whether it fetches)."""
    text = str(card.get("oracle_text", card.get("text", "")) or "")
    colors, fetches = set(), False
    # "Spend this mana only on ..." doesn't fix a deck's colors. The limit counts for
    # the ability it is in: another one can say "Activate only as a sorcery".
    clauses = [
        (clause, re.search(r"\bonly\b", ability, re.I))
        for ability in text.split("\n")
        for clause in ability.split(".")
    ]
    for clause, limited in clauses:
        added = re.split(r"\badd\b", clause, maxsplit=1, flags=re.I)
        if len(added) > 1:
            colors.update(re.findall(r"\{([WUBRG])\}", added[1]))
            if not limited and re.search(r"any (one )?color|any type", clause, re.I):
                colors.update(constants.CARD_COLORS)
        if re.search(r"search your library", clause, re.I):
            named = {
                color
                for basic, color in _BASIC_TYPES.items()
                if re.search(rf"\b{basic}\b", clause)
            }
            if named or re.search(r"basic land", clause, re.I):
                colors.update(named or constants.CARD_COLORS)
                fetches = True
    return colors, fetches
