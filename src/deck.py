"""
src/deck.py
One main deck together with its sideboard.

A Deck never changes in place: every edit returns a new one, so a background
thread can keep reading the deck it was given. Each card name has one entry per
side, and its "count" says how many copies there are.

Plains, Island, Swamp, Mountain and Forest are free in Limited. They can always
be added to the main deck, disappear when removed and are never listed in the
sideboard. Snow-covered basics and Wastes are cards of the pool like any other.
"""

from collections import Counter
from dataclasses import dataclass, replace
from typing import TYPE_CHECKING, Dict, Iterable, List, Mapping, Tuple

from src import constants
from src.advisor.mana_base import calculate_dynamic_mana_base, get_strict_colors, is_castable
from src.card_utils import overall_win_rate
from src.mana_cost import mana_color_demand

if TYPE_CHECKING:
    # Importing these at runtime would close a cycle through deck_scorer.
    from src.advisor.deck_builder import BuildContext
    from src.card_logic import DeckMetrics

DECK_SIZE = 40
_FREE_LAND_COLORS = {"Plains": "W", "Island": "U", "Swamp": "B", "Mountain": "R", "Forest": "G"}
_NOT_CREATURE_TYPES = {
    "Creature",
    "Instant",
    "Sorcery",
    "Enchantment",
    "Artifact",
    "Planeswalker",
    "Land",
    "Legendary",
    "Basic",
    "Snow",
    "World",
    "Tribal",
    "Kindred",
    "Ongoing",
}


def is_free_land(name: str) -> bool:
    """Whether a Limited deck may have any number of these. constants.BASIC_LANDS
    also lists the snow-covered basics and Wastes, which must be in the pool."""
    return name in _FREE_LAND_COLORS


def _free_land(name: str) -> Dict:
    return {
        "name": name,
        "cmc": 0,
        "types": ["Land", "Basic"],
        "colors": [_FREE_LAND_COLORS[name]],
    }


def _copies(cards: Iterable[Dict]) -> int:
    return sum(c["count"] for c in cards)


def _add(cards: Tuple[Dict, ...], card: Dict, count: int) -> Tuple[Dict, ...]:
    if any(c["name"] == card["name"] for c in cards):
        return tuple(
            {**c, "count": c["count"] + count} if c["name"] == card["name"] else c
            for c in cards
        )
    return cards + ({**card, "count": count},)


def _move(
    source: Tuple[Dict, ...], target: Tuple[Dict, ...], name: str, count: int
) -> Tuple[Tuple[Dict, ...], Tuple[Dict, ...]] | None:
    """Both sides after the move, or None if source has too few copies."""
    card = next((c for c in source if c["name"] == name), None)
    if card is None or not 0 < count <= card["count"]:
        return None
    left = tuple(
        {**c, "count": c["count"] - count} if c is card else c
        for c in source
        if c is not card or c["count"] > count
    )
    return left, target if is_free_land(name) else _add(target, card, count)


@dataclass(frozen=True)
class DeckStats:
    """What a main deck is made of. Every number counts copies."""

    metrics: "DeckMetrics"
    color_pips: Dict[str, int]
    tags: Dict[str, int]
    creature_types: Dict[str, int]


@dataclass(frozen=True)
class Deck:
    """build_context holds the scoring inputs of a deck imported from Suggest
    Deck. It stays with the deck until a spell is moved by hand."""

    main: Tuple[Dict, ...] = ()
    sideboard: Tuple[Dict, ...] = ()
    build_context: "BuildContext | None" = None

    @classmethod
    def from_lists(
        cls,
        main: Iterable[Dict],
        sideboard: Iterable[Dict] = (),
        build_context: "BuildContext | None" = None,
    ) -> "Deck":
        """A deck of these cards. Entries may be stacked or one per copy."""
        sides = [(), ()]
        for card in main:
            sides[0] = _add(sides[0], card, card.get("count", 1))
        for card in sideboard:
            if not is_free_land(card["name"]):
                sides[1] = _add(sides[1], card, card.get("count", 1))
        return cls(sides[0], sides[1], build_context)

    @classmethod
    def from_pool(cls, pool: Iterable[Dict], main_counts: Mapping[str, int]) -> "Deck":
        """The deck with main_counts copies of each card in the main deck and the
        rest of the pool in the sideboard. Copies the pool lacks are left out."""
        cards, owned = {}, {}
        for card in pool:
            name = card.get("name")
            if name:
                cards.setdefault(name, card)
                owned[name] = owned.get(name, 0) + card.get("count", 1)

        main = []
        for name, count in main_counts.items():
            if not is_free_land(name):
                count = min(count, owned.get(name, 0))
            if count > 0:
                main.append({**(cards.get(name) or _free_land(name)), "count": count})

        sideboard = [
            {**cards[name], "count": count - main_counts.get(name, 0)}
            for name, count in owned.items()
            if not is_free_land(name) and count > main_counts.get(name, 0)
        ]
        return cls(tuple(main), tuple(sideboard))

    @property
    def size(self) -> int:
        """Cards in the main deck."""
        return _copies(self.main)

    @property
    def spells(self) -> Tuple[Dict, ...]:
        """The main deck's nonland cards."""
        return tuple(c for c in self.main if "Land" not in c.get("types", []))

    @property
    def _preferred_colors(self) -> List[str]:
        """The colors an imported build pays hybrid mana with."""
        colors = self.build_context.colors if self.build_context else ()
        return [c for c in colors if c in constants.CARD_COLORS]

    @property
    def color_pips(self) -> Dict[str, int]:
        """The deck's mana requirements after choosing how to pay hybrid costs."""
        return mana_color_demand(self.spells, self._preferred_colors)

    def suggest_curve_swap(self, colors: List[str]) -> Tuple[str, str] | None:
        """An expensive spell to cut and a cheap creature in the deck's colors."""
        expensive = [c for c in self.spells if int(c.get("cmc", 0)) >= 5]
        cheap = [
            c for c in self.sideboard
            if int(c.get("cmc", 0)) <= 3
            and "Land" not in c.get("types", [])
            and "Creature" in c.get("types", [])
            and is_castable(c, colors, strict=True)
        ]
        if not expensive or not cheap:
            return None
        return (
            min(expensive, key=overall_win_rate)["name"],
            max(cheap, key=overall_win_rate)["name"],
        )

    def _with_sides(self, main, sideboard) -> "Deck":
        """This deck with new sides. Changed spells drop the scoring inputs."""
        deck = replace(self, main=main, sideboard=sideboard)
        return deck if deck.spells == self.spells else replace(deck, build_context=None)

    def move_to_main(self, name: str, count: int = 1) -> "Deck":
        """This deck with count copies moved to the main deck, or this same deck
        if the sideboard has fewer."""
        if is_free_land(name) and count > 0:
            return self._with_sides(
                _add(self.main, _free_land(name), count), self.sideboard
            )
        moved = _move(self.sideboard, self.main, name, count)
        return self._with_sides(moved[1], moved[0]) if moved else self

    def move_to_sideboard(self, name: str, count: int = 1) -> "Deck":
        """This deck with count copies moved out of the main deck, or this same
        deck if the main deck has fewer."""
        moved = _move(self.main, self.sideboard, name, count)
        return self._with_sides(*moved) if moved else self

    def clear(self) -> "Deck":
        """This deck with the whole main deck moved to the sideboard."""
        deck = self
        for card in self.main:
            deck = deck.move_to_sideboard(card["name"], card["count"])
        return replace(deck, build_context=None)

    def add_picks(self, pool: Iterable[Dict]) -> "Deck":
        """This deck with the pool's copies it doesn't have yet in the sideboard,
        or this same deck if it has them all."""
        have = Counter()
        for card in self.main + self.sideboard:
            have[card["name"]] += card["count"]
        sideboard = self.sideboard
        for card in Deck.from_lists((), pool).sideboard:
            new = card["count"] - have[card["name"]]
            if new > 0:
                sideboard = _add(sideboard, card, new)
        return self if sideboard is self.sideboard else replace(self, sideboard=sideboard)

    def stats(self) -> DeckStats:
        from src.card_logic import get_deck_metrics

        tags, creature_types = Counter(), Counter()
        for card in self.spells:
            for tag in card.get("tags", []):
                tags[tag] += card["count"]
        for card in self.main:
            types = card.get("types", [])
            if "Creature" in types:
                for name in types:
                    if name not in _NOT_CREATURE_TYPES:
                        creature_types[name] += card["count"]
        return DeckStats(
            metrics=get_deck_metrics(self.main),
            color_pips=self.color_pips,
            tags=dict(tags),
            creature_types=dict(creature_types),
        )

    def auto_lands(self) -> "Deck":
        """This deck filled to 40 cards: nonbasics that fit, best win rate first,
        then the basics the mana base rule picks. Nonbasics that don't fit go to
        the sideboard. A deck without spells is returned as it is."""
        spells = list(self.spells)
        if not spells:
            return self

        deck = self
        for card in self.main:
            if is_free_land(card["name"]):
                deck = deck.move_to_sideboard(card["name"], card["count"])

        slots = max(0, DECK_SIZE - _copies(spells))
        nonbasics = [c for c in deck.main if "Land" in c.get("types", [])]
        extra = _copies(nonbasics) - slots
        # Worst first; of equals, the later one goes first
        for card in sorted(reversed(nonbasics), key=overall_win_rate):
            if extra <= 0:
                break
            cut = min(card["count"], extra)
            deck = deck.move_to_sideboard(card["name"], cut)
            extra -= cut

        nonbasics = [c for c in deck.main if "Land" in c.get("types", [])]
        basics = calculate_dynamic_mana_base(
            spells,
            nonbasics,
            self._preferred_colors
            or get_strict_colors(spells)
            or list(constants.CARD_COLORS),
            forced_count=slots - _copies(nonbasics),
        )
        for basic in basics:
            deck = deck.move_to_main(basic["name"], basic["count"])
        return deck
