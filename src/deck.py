"""
src/deck.py
One main deck together with its sideboard.

A Deck never changes in place: every edit returns a new one, so a background
thread can keep reading the deck it was given. Each card name has one entry per
side, and its "count" says how many copies there are.

Arena supplies basic lands for free. They can always be added to the main deck,
disappear when removed and are never listed in the sideboard.
"""

from dataclasses import dataclass
from typing import Dict, Iterable, Mapping, Tuple

from src import constants
from src.advisor.mana_base import calculate_dynamic_mana_base, get_strict_colors

DECK_SIZE = 40
_BASIC_COLORS = {"Plains": "W", "Island": "U", "Swamp": "B", "Mountain": "R", "Forest": "G"}


def is_basic_land(name: str) -> bool:
    return name in constants.BASIC_LANDS


def _basic_land(name: str) -> Dict:
    color = _BASIC_COLORS.get(name.removeprefix("Snow-Covered "))
    return {
        "name": name,
        "cmc": 0,
        "types": ["Land", "Basic"],
        "colors": [color] if color else [],
    }


def _all_decks_win_rate(card: Dict) -> float:
    return float(card.get("deck_colors", {}).get("All Decks", {}).get("gihwr") or 0.0)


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
    return left, target if is_basic_land(name) else _add(target, card, count)


@dataclass(frozen=True)
class Deck:
    main: Tuple[Dict, ...] = ()
    sideboard: Tuple[Dict, ...] = ()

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
            if not is_basic_land(name):
                count = min(count, owned.get(name, 0))
            if count > 0:
                main.append({**(cards.get(name) or _basic_land(name)), "count": count})

        sideboard = [
            {**cards[name], "count": count - main_counts.get(name, 0)}
            for name, count in owned.items()
            if not is_basic_land(name) and count > main_counts.get(name, 0)
        ]
        return cls(tuple(main), tuple(sideboard))

    def move_to_main(self, name: str, count: int = 1) -> "Deck":
        """This deck with count copies moved to the main deck, or this same deck
        if the sideboard has fewer."""
        if is_basic_land(name) and count > 0:
            return Deck(_add(self.main, _basic_land(name), count), self.sideboard)
        moved = _move(self.sideboard, self.main, name, count)
        return Deck(moved[1], moved[0]) if moved else self

    def move_to_sideboard(self, name: str, count: int = 1) -> "Deck":
        """This deck with count copies moved out of the main deck, or this same
        deck if the main deck has fewer."""
        moved = _move(self.main, self.sideboard, name, count)
        return Deck(*moved) if moved else self

    def auto_lands(self) -> "Deck":
        """This deck filled to 40 cards: nonbasics that fit, best win rate first,
        then the basics the mana base rule picks. Nonbasics that don't fit go to
        the sideboard. A deck without spells is returned as it is."""
        spells = [c for c in self.main if "Land" not in c.get("types", [])]
        if not spells:
            return self

        deck = self
        for card in self.main:
            if is_basic_land(card["name"]):
                deck = deck.move_to_sideboard(card["name"], card["count"])

        slots = max(0, DECK_SIZE - _copies(spells))
        nonbasics = [c for c in deck.main if "Land" in c.get("types", [])]
        extra = _copies(nonbasics) - slots
        # Worst first; of equals, the later one goes first
        for card in sorted(reversed(nonbasics), key=_all_decks_win_rate):
            if extra <= 0:
                break
            cut = min(card["count"], extra)
            deck = deck.move_to_sideboard(card["name"], cut)
            extra -= cut

        nonbasics = [c for c in deck.main if "Land" in c.get("types", [])]
        basics = calculate_dynamic_mana_base(
            spells,
            nonbasics,
            get_strict_colors(spells) or list(constants.CARD_COLORS),
            forced_count=slots - _copies(nonbasics),
        )
        for basic in basics:
            deck = deck.move_to_main(basic["name"], basic["count"])
        return deck
