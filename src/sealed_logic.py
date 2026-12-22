"""
src/sealed_logic.py
Core data structures and Day-1 Heuristic Engine for the Sealed Studio.
Manages multi-deck variants and calculates card power without 17Lands data.
"""

import json
import os
import logging
from typing import List, Dict, Optional, Tuple
from src import constants
from src.deck import Deck, is_basic_land

logger = logging.getLogger(__name__)


class HeuristicEvaluator:
    """
    Evaluates card power purely based on Scryfall metadata (Rarity, CMC, Tags).
    Generates a score from 40.0 to 68.0 to seamlessly substitute for 17Lands GIHWR.
    """

    BASE_SCORES = {
        "common": 52.0,  # ~C-
        "uncommon": 54.0,  # ~C
        "rare": 58.0,  # ~B-
        "mythic": 60.0,  # ~B
    }

    @classmethod
    def evaluate(cls, card: Dict) -> float:
        from src.card_logic import get_functional_cmc

        rarity = str(card.get("rarity", "common")).lower()
        score = cls.BASE_SCORES.get(rarity, 52.0)

        cmc = get_functional_cmc(card)
        tags = card.get("tags", [])
        types = card.get("types", [])

        # 1. Evaluate Removal
        if "removal" in tags:
            if cmc <= 2:
                score += 6.0  # Premium removal
            elif cmc <= 4:
                score += 4.0
            else:
                score += 1.5  # Clunky removal

        # 2. Evaluate Fixing & Ramp
        if "fixing_ramp" in tags:
            if cmc <= 3:
                score += 4.0
            else:
                score += 1.5

        # 3. Evaluate Impact
        if "evasion" in tags:
            score += 2.5
        if "card_advantage" in tags:
            score += 3.0

        # 4. Evaluate Curve / Tempo
        if "Creature" in types:
            if cmc == 2:
                score += 1.5
            elif cmc == 3:
                score += 1.0
            elif cmc >= 5:
                # Check for protective/impactful keywords that justify the cost
                good_tags = any(
                    t in tags
                    for t in [
                        "removal",
                        "evasion",
                        "card_advantage",
                        "lifegain",
                        "protection",
                        "token_maker",
                        "mana_sink",
                    ]
                )
                text = str(card.get("oracle_text", card.get("text", ""))).lower()
                good_keywords = any(
                    kw in text
                    for kw in [
                        "vigilance",
                        "reach",
                        "trample",
                        "haste",
                        "ward",
                        "hexproof",
                        "lifelink",
                        "indestructible",
                        "double strike",
                        "first strike",
                    ]
                )

                if not good_tags and not good_keywords:
                    score -= 4.0  # Penalize big dumb vanilla creatures

        # 5. Minor Synergy
        if "combat_trick" in tags:
            score -= 1.0
        if "protection" in tags:
            score += 1.0

        return max(40.0, min(68.0, score))


class SealedVariant:
    """Represents a single deck build within a Sealed Session."""

    def __init__(self, name: str):
        self.name = name
        self.main_deck_counts: Dict[str, int] = {}

    def add_card(self, card_name: str, count: int = 1):
        self.main_deck_counts[card_name] = (
            self.main_deck_counts.get(card_name, 0) + count
        )

    def to_dict(self) -> Dict:
        return {"name": self.name, "main_deck_counts": self.main_deck_counts}

    @classmethod
    def from_dict(cls, data: Dict) -> "SealedVariant":
        variant = cls(data.get("name", "Unnamed Variant"))
        variant.main_deck_counts = data.get("main_deck_counts", {})
        return variant


class SealedSession:
    """The master state manager for the Sealed Studio."""

    def __init__(self, session_id: str):
        self.session_id = session_id
        self.master_pool: List[Dict] = []
        self.variants: Dict[str, SealedVariant] = {}
        self.active_variant_name: str = ""
        self._pool_inventory: Dict[str, int] = {}

    def load_pool(self, raw_pool: List[Dict]):
        self.master_pool = raw_pool
        self._pool_inventory.clear()

        for card in raw_pool:
            name = card.get(constants.DATA_FIELD_NAME)
            count = card.get(constants.DATA_FIELD_COUNT, 1)
            if name:
                self._pool_inventory[name] = self._pool_inventory.get(name, 0) + count

        if not self.variants:
            self.create_variant("Build 1")

    def create_variant(self, name: str, copy_from: Optional[str] = None):
        base_name = name
        counter = 1
        while name in self.variants:
            name = f"{base_name} ({counter})"
            counter += 1

        new_variant = SealedVariant(name)
        if copy_from and copy_from in self.variants:
            new_variant.main_deck_counts = self.variants[
                copy_from
            ].main_deck_counts.copy()

        self.variants[name] = new_variant
        self.active_variant_name = name

    def delete_variant(self, name: str):
        if name in self.variants and len(self.variants) > 1:
            del self.variants[name]
            if self.active_variant_name == name:
                self.active_variant_name = list(self.variants.keys())[0]

    def rename_variant(self, old_name: str, new_name: str) -> bool:
        if old_name in self.variants and new_name not in self.variants:
            variant = self.variants.pop(old_name)
            variant.name = new_name
            self.variants[new_name] = variant
            if self.active_variant_name == old_name:
                self.active_variant_name = new_name
            return True
        return False

    def _active_deck(self) -> Deck:
        """The active build as a deck; empty if there is no active build."""
        if not self.active_variant_name:
            return Deck()
        variant = self.variants[self.active_variant_name]
        return Deck.from_pool(self.master_pool, variant.main_deck_counts)

    def _store(self, deck: Deck):
        """Makes the active build's main deck that of deck."""
        if self.active_variant_name:
            self.variants[self.active_variant_name].main_deck_counts = {
                c["name"]: c["count"] for c in deck.main
            }

    def _pool_name(self, card_name: str) -> str:
        """The pool's name for a card. MTGA exports often list only the front
        face of a double-faced card."""
        if card_name in self._pool_inventory:
            return card_name
        front = f"{card_name} //"
        return next((k for k in self._pool_inventory if k.startswith(front)), card_name)

    def move_to_main(self, card_name: str, count: int = 1) -> bool:
        """False, with nothing moved, if the sideboard has too few copies."""
        if not self.active_variant_name:
            return False
        deck = self._active_deck()
        moved = deck.move_to_main(self._pool_name(card_name), count)
        self._store(moved)
        return moved is not deck

    def move_to_sideboard(self, card_name: str, count: int = 1):
        self._store(
            self._active_deck().move_to_sideboard(self._pool_name(card_name), count)
        )

    def apply_auto_lands(self):
        self._store(self._active_deck().auto_lands())

    def get_active_deck_lists(self) -> Tuple[List[Dict], List[Dict]]:
        deck = self._active_deck()
        return list(deck.main), list(deck.sideboard)

    def save_session(self):
        filepath = os.path.join(constants.TEMP_FOLDER, f"sealed_{self.session_id}.json")
        try:
            data = {
                "session_id": self.session_id,
                "active_variant_name": self.active_variant_name,
                "variants": {k: v.to_dict() for k, v in self.variants.items()},
            }
            with open(filepath, "w", encoding="utf-8") as f:
                json.dump(data, f, indent=4)
        except Exception as e:
            logger.error(f"Failed to save sealed session: {e}")

    @classmethod
    def load_session(
        cls, session_id: str, raw_pool: List[Dict]
    ) -> Optional["SealedSession"]:
        filepath = os.path.join(constants.TEMP_FOLDER, f"sealed_{session_id}.json")
        if not os.path.exists(filepath):
            return None
        try:
            with open(filepath, "r", encoding="utf-8") as f:
                data = json.load(f)
            if data.get("session_id") != session_id:
                return None

            session = cls(session_id)
            session.load_pool(raw_pool)
            session.active_variant_name = data.get("active_variant_name", "")
            for k, v_data in data.get("variants", {}).items():
                variant = SealedVariant.from_dict(v_data)
                variant.main_deck_counts = {
                    name: count if is_basic_land(name) else min(
                        count, session._pool_inventory[name]
                    )
                    for name, count in variant.main_deck_counts.items()
                    if is_basic_land(name) or name in session._pool_inventory
                }
                session.variants[k] = variant
            return session
        except Exception:
            return None


def generate_sealed_shells(session: SealedSession, metrics, tier_data=None) -> None:
    """
    Analyzes the SealedSession's master pool and mathematically generates
    the top 3 distinct shells, loading them directly into the session variants.
    """
    from src.card_logic import (
        identify_top_pairs,
        build_variant_consistency,
        build_variant_greedy,
        build_variant_curve,
        calculate_holistic_score,
    )

    pool = session.master_pool
    if not pool or len(pool) < 40:
        return

    session.variants.clear()
    top_pairs = identify_top_pairs(pool, metrics, tier_data)
    if not top_pairs:
        top_pairs = [["W", "U"]]

    primary_pair = top_pairs[0]

    # 1. Safe 2-Color (Was "Best 2-Color")
    con_deck = build_variant_consistency(pool, primary_pair, metrics, tier_data)
    if con_deck:
        score, _ = calculate_holistic_score(
            con_deck, primary_pair, len(pool), metrics, tier_data
        )
        variant = SealedVariant(f"Safe 2-Color ({''.join(primary_pair)}) [{score:.0f}]")
        for c in con_deck:
            variant.add_card(c["name"], c.get("count", 1))
        session.variants[variant.name] = variant
        session.active_variant_name = variant.name

    # 2. Greedy Splash
    greedy_deck, splash_color = build_variant_greedy(
        pool, primary_pair, metrics, tier_data
    )
    if greedy_deck and splash_color:
        target_colors = primary_pair + [splash_color]
        score, _ = calculate_holistic_score(
            greedy_deck,
            target_colors,
            len(pool),
            metrics,
            tier_data,
            splash_colors=[splash_color],
        )
        variant = SealedVariant(f"Greedy Splash (+{splash_color}) [{score:.0f}]")
        for c in greedy_deck:
            variant.add_card(c["name"], c.get("count", 1))
        session.variants[variant.name] = variant

    # 3. Aggro / Tempo
    secondary_pair = top_pairs[1] if len(top_pairs) > 1 else primary_pair
    tempo_deck = build_variant_curve(pool, secondary_pair, metrics, tier_data)
    if tempo_deck:
        score, _ = calculate_holistic_score(
            tempo_deck, secondary_pair, len(pool), metrics, tier_data
        )
        variant = SealedVariant(
            f"Aggro Curve ({''.join(secondary_pair)}) [{score:.0f}]"
        )
        for c in tempo_deck:
            variant.add_card(c["name"], c.get("count", 1))
        if variant.name not in session.variants:
            session.variants[variant.name] = variant

    if not session.variants:
        session.create_variant("Empty Build")
