"""
src/advisor/engine.py
The "Compositional Brain" (v5.5 Pro-Tour Architecture)
"""

import statistics
import logging
import math
from copy import deepcopy
import numpy as np
from typing import List, Dict, Any, Tuple
from src.advisor.schema import Recommendation
from src.advisor.deck_value import marginal_values
from src import constants
from src.card_utils import get_functional_cmc
from src.advisor.mana_base import count_fixing, is_castable
from src.mana_cost import off_color_requirements
from src.utils import normalize_color_string

logger = logging.getLogger(__name__)


class DraftAdvisor:
    TOTAL_PICKS = 45
    TARGET_EARLY_PLAYS = 7
    TARGET_HARD_REMOVAL = 3
    BOMB_Z_SCORE = 1.5
    IWD_PREMIUM_THRESHOLD = 4.5
    # Score a card at its overall win rate plus a weight times how much better
    # it does in the current archetype. The weight starts at ARCH_WEIGHT_START
    # and grows by ARCH_WEIGHT_RAMP / ARCH_RAMP_PICKS a pick within the pack:
    # 0.65 at pick 1 and 1.21 at pick 13, the last choice in a 14-card pack.
    # It stops growing at pick ARCH_RAMP_PICKS, at 1.3. Pick-Two drafts take
    # two cards a pick, so their pick N counts as pick 2N - 1, when as many
    # cards have left the pack.
    # Above 1, this also covers the bonus archetype cards used to get on top.
    # Replaying 30,000 17Lands drafts twice, these weights (three times the
    # old ones) matched drafters' picks 0.2-0.3 points more often than that
    # bonus did, and following them was more closely tied to drafters' wins.
    ARCH_RAMP_PICKS = 15
    ARCH_WEIGHT_START = 0.6
    ARCH_WEIGHT_RAMP = 0.7
    # Name the archetype in a card's reasons once it moves the card's score by
    # this many points (15 points is one standard deviation of win rate).
    ARCH_REASON_POINTS = 5.0
    # Add each card's value to the deck: how much it raises the deck score of
    # the pool's best quick build (src/advisor/deck_value.py). Its z over the
    # pack's distinct cards moves the card by this many SDs of the pack's
    # scores. Replaying 19 sets with ratings held out from the judge, weight 1
    # raised the simulated decks' win rate by 0.8 points (45 SEs) and left how
    # well picks match drafters' unchanged.
    DECK_VALUE_WEIGHT = 1.0
    DOUBLE_PIP_REASON = "Uncastable (Double Pip)"
    # The last pick's values: the app refreshes advice more than once a pick.
    _deck_value_memo = (None, None, None)

    def __init__(self, set_metrics, taken_cards: List[Dict]):
        self.metrics = set_metrics
        self.pool = taken_cards or []

        # 1. Base statistical baselines
        self.global_mean, self.global_std = self.metrics.get_metrics(
            "All Decks", "gihwr"
        )
        if self.global_mean <= 0:
            self.global_mean = 54.0
        if self.global_std <= 0:
            self.global_std = 4.0

        # 2. Identify established lane
        self.main_colors, self.color_counts = self._identify_main_colors()
        self.main_archetype = (
            normalize_color_string("".join(self.main_colors[:2]))
            if len(self.main_colors) >= 2
            else "All Decks"
        )
        self.active_colors = self.main_colors

        # 3. Analyze Pool Needs
        self.fixing_map = count_fixing(self.pool)
        self.pool_metrics = self._analyze_pool()

    def evaluate_pack(
        self,
        pack_cards: List[Dict],
        current_pick: int,
        current_pack: int = 1,
        cards_per_pick: int = 1,
        number_of_players: int = 8,
    ) -> List[Recommendation]:
        if not pack_cards:
            return []
        safe_pick = max(1, min(self.TOTAL_PICKS, current_pick))
        pack_number = max(1, current_pack)
        # Express progress as cards removed, not passing rounds. In Pick-Two,
        # pick 5 has removed eight cards, just like pick 9 in a normal draft.
        effective_pick = (safe_pick - 1) * max(1, cards_per_pick) + 1

        pack_wrs = []
        for c in pack_cards:
            try:
                wr = float(
                    c.get("deck_colors", {}).get("All Decks", {}).get("gihwr", 0.0)
                )
                if wr > 0:
                    pack_wrs.append(wr)
            except:
                continue

        pack_mean = statistics.mean(pack_wrs) if pack_wrs else self.global_mean
        pack_std = statistics.pstdev(pack_wrs) if len(pack_wrs) > 1 else self.global_std
        if pack_std <= 0:
            pack_std = self.global_std

        pack_cards_sorted = sorted(
            pack_cards,
            key=lambda c: float(
                c.get("deck_colors", {}).get("All Decks", {}).get("gihwr", 0.0) or 0.0
            ),
            reverse=True,
        )
        pack_ranks = {
            str(c.get("name", "Unknown")).strip(): i
            for i, c in enumerate(pack_cards_sorted)
        }

        recommendations = []
        deck_candidates = []
        for card in pack_cards:
            try:
                name = str(card.get("name", "Unknown")).strip()
                stats = card.get("deck_colors", {}).get("All Decks", {})
                raw_gihwr, raw_iwd = (
                    float(stats.get("gihwr", 0.0)),
                    float(stats.get("iwd", 0.0)),
                )
                reasons = []

                # --- STEP 1: Blended Base Score ---
                base_score = self._calculate_weighted_score(card, effective_pick)

                # --- STEP 2: Bomb Detection ---
                z_score = (raw_gihwr - pack_mean) / pack_std
                iwd_mult = (
                    1.15
                    if (raw_iwd > self.IWD_PREMIUM_THRESHOLD and z_score > 1.0)
                    else 1.0
                )
                power_bonus = max(0, z_score * 10 * iwd_mult) if z_score > 0.5 else 0

                # --- STEP 3: Lane ---
                # The card's win rate in the lane's pair is already blended into
                # the base score; say so when it moved the card noticeably, then
                # favor cards in the lane's colors.
                arch_points = base_score - self._score_from_wr(raw_gihwr)
                if abs(arch_points) >= self.ARCH_REASON_POINTS:
                    word = "Better" if arch_points > 0 else "Worse"
                    reasons.append(
                        f"{word} in {self.main_archetype} ({arch_points:+.1f})"
                    )
                is_on_lane = is_castable(card, self.main_colors)
                if len(self.main_colors) >= 2 and is_on_lane:
                    base_score *= 1.1

                # --- STEP 4: Castability (Pip-Sensitive Discipline & Premium Splashing) ---
                cast_mult, cast_reason = self._calculate_castability_v5(
                    card, pack_number, effective_pick, z_score
                )
                if cast_reason:
                    reasons.append(cast_reason)

                # --- STEP 5: Composition & Synergies ---
                role_mult, role_reason = self._calculate_composition_bonus(
                    card, pack_number
                )
                if role_reason:
                    reasons.append(role_reason)

                # --- STEP 6: Wheel chance (shown, not scored) ---
                rank_in_pack = pack_ranks.get(name, 99)
                wheel_pct = self._wheel_chance(
                    card, safe_pick, rank_in_pack,
                    pack_size=len(pack_cards),
                    cards_per_pick=cards_per_pick,
                    number_of_players=number_of_players,
                )

                # === MASTER ALGORITHM ===
                final_score = (
                    (base_score + power_bonus) * cast_mult * role_mult
                )

                is_basic_land = name in constants.BASIC_LANDS or (
                    "Basic" in card.get("types", []) and "Land" in card.get("types", [])
                )

                if is_basic_land:
                    final_score = 0.0
                    if len(pack_cards) == 1:
                        reasons = ["This is the only available option."]
                    else:
                        reasons = ["Basic Land (Skip)"]

                if iwd_mult > 1.0 and final_score > 0:
                    reasons.insert(0, "TRUE BOMB (High IWD)")

                recommendations.append(
                    Recommendation(
                        card_name=name,
                        contextual_score=round(max(0.0, final_score), 1),
                        z_score=round(z_score, 2),
                        wheel_chance=wheel_pct,
                        reasoning=reasons,
                        is_elite=(
                            (z_score >= self.BOMB_Z_SCORE and cast_mult > 0.4)
                            if not is_basic_land
                            else False
                        ),
                        tags=card.get("tags", []),
                    )
                )
                # Quick builds can change colors. They must not promote a
                # basic land or undo the double-pip castability rule.
                if not is_basic_land and cast_reason != self.DOUBLE_PIP_REASON:
                    deck_candidates.append(recommendations[-1])
            except Exception as e:
                logger.warning(f"Advisor error: {e}")
                continue

        self._add_deck_value(deck_candidates, pack_cards)
        return sorted(recommendations, key=lambda x: x.contextual_score, reverse=True)

    def _add_deck_value(self, recommendations, pack_cards):
        """Move each recommendation by its card's value to the deck (in place).

        score + DECK_VALUE_WEIGHT × SD(scores) × z(value), with the SD and the
        z taken over the pack's distinct cards. A pack whose cards all add the
        same keeps its scores."""
        scores = {}
        for rec in recommendations:
            scores.setdefault(rec.card_name, rec.contextual_score)
        if len(scores) < 2 or not self.DECK_VALUE_WEIGHT:
            return
        try:
            values = self._deck_values(pack_cards)
        except Exception as e:
            logger.warning(f"Deck value error: {e}")
            return
        values = {
            name: value for name, value in values.items()
            if name in scores and isinstance(value, (int, float)) and math.isfinite(value)
        }
        if len(values) < 2:
            return
        spread = statistics.pstdev(values.values())
        if spread <= 0:
            return
        mean = statistics.fmean(values.values())
        step = self.DECK_VALUE_WEIGHT * (statistics.pstdev(scores.values()) or 1.0)
        for rec in recommendations:
            shift = step * (values.get(rec.card_name, mean) - mean) / spread
            rec.contextual_score = round(rec.contextual_score + shift, 1)
            if abs(shift) >= self.ARCH_REASON_POINTS:
                word = "Better" if shift > 0 else "Worse"
                rec.reasoning.append(f"{word} for the deck ({shift:+.1f})")

    def _deck_values(self, pack_cards):
        """{card name: value to the deck} for the pack, from the memo if the
        pick is the last one asked about."""
        # Stacked copies and ratings can change in place between refreshes.
        # Keep one snapshot, taken only when the pick changes.
        key = (self.pool, pack_cards)
        metrics, memo_key, values = DraftAdvisor._deck_value_memo
        if metrics is not self.metrics or memo_key != key:
            values = {
                str(name).strip(): value
                for name, value in marginal_values(
                    pack_cards, self.pool, self.metrics
                ).items()
            }
            DraftAdvisor._deck_value_memo = (self.metrics, deepcopy(key), values)
        return values

    def _identify_main_colors(self) -> Tuple[List[str], Dict[str, float]]:
        color_weights, color_counts = (
            {c: 0.0 for c in constants.CARD_COLORS},
            {c: 0 for c in constants.CARD_COLORS},
        )
        playable_threshold, total_pool_size = (
            self.global_mean - self.global_std,
            len(self.pool),
        )
        for idx, c in enumerate(self.pool):
            try:
                colors = c.get("colors", [])
                wr = float(
                    c.get("deck_colors", {}).get("All Decks", {}).get("gihwr", 0.0)
                )
                if "Land" not in c.get("types", []):
                    for col in colors:
                        color_counts[col] += 1
                if wr < playable_threshold:
                    continue
                base_points = max(
                    0.2, 1.0 + 2.0 * ((wr - self.global_mean) / self.global_std)
                )
                recency_mult = 1.0 + (2.0 * (idx / max(1, total_pool_size)))
                for color in colors:
                    if color in color_weights:
                        color_weights[color] += base_points * recency_mult
            except:
                continue
        sorted_w = sorted(color_weights.items(), key=lambda x: x[1], reverse=True)
        main_colors = []
        if total_pool_size >= 15 and sum(color_counts.values()) > 5:
            threshold = sum(color_counts.values()) * 0.15
            leader_set = [
                v[0]
                for v in sorted(color_counts.items(), key=lambda x: x[1], reverse=True)[
                    :2
                ]
                if v[1] > 0
            ]
            for col, weight in sorted_w:
                if col in leader_set or color_counts[col] >= threshold:
                    main_colors.append(col)
        else:
            for col, weight in sorted_w:
                if weight >= 2.5:
                    main_colors.append(col)
        return main_colors[:3], color_counts

    def _analyze_pool(self) -> Dict[str, Any]:
        early_plays, hard_removal_count, fixing_count = 0, 0, 0
        off_color_playables = 0
        creature_count = 0

        for c in self.pool:
            try:
                cmc, tags = get_functional_cmc(c), c.get("tags", [])
                colors = c.get("colors", [])
                types = c.get("types", [])

                if "Creature" in types:
                    creature_count += 1
                    if cmc <= 2:
                        early_plays += 1

                if "removal" in tags:
                    hard_removal_count += 1
                    if cmc <= 2 and "Creature" not in types:
                        early_plays += 1
                if "fixing_ramp" in tags or ("Land" in types and len(colors) > 1):
                    fixing_count += 1

                wr = float(
                    c.get("deck_colors", {}).get("All Decks", {}).get("gihwr", 0.0)
                )

                is_off_color = False
                if self.main_colors and colors:
                    is_off_color = not is_castable(c, self.main_colors)

                if is_off_color and wr > (self.global_mean - self.global_std):
                    off_color_playables += 1
            except:
                continue
        return {
            "early_plays": early_plays,
            "hard_removal_count": hard_removal_count,
            "fixing_count": fixing_count,
            "off_color_playables": off_color_playables,
            "creature_count": creature_count,
        }

    def _calculate_composition_bonus(self, card: Dict, pack: int) -> Tuple[float, str]:
        tags, cmc = card.get("tags", []), get_functional_cmc(card)
        types = card.get("types", [])

        # 1. Creature Quota Check
        if pack >= 2 and "Creature" in types:
            projected_creatures = self.pool_metrics["creature_count"] * (
                self.TOTAL_PICKS / max(1, len(self.pool))
            )
            if projected_creatures < 13:
                return 1.25, "Critical: Needs Creatures"

        # 2. Fixing Hunger
        if "Land" in types or "fixing_ramp" in tags:
            off_color_playables = self.pool_metrics.get("off_color_playables", 0)
            fixing_count = self.pool_metrics.get("fixing_count", 0)

            if (
                pack >= 2
                and off_color_playables > 0
                and fixing_count <= off_color_playables
            ):
                return 1.4, "Critical: Needs Fixing"

            return 1.0, ""

        # 3. Removal Check
        if (
            "removal" in tags
            and pack >= 2
            and self.pool_metrics["hard_removal_count"] < self.TARGET_HARD_REMOVAL
        ):
            return 1.3, "Critical: Needs Removal"

        # 4. Early Interaction
        if cmc <= 2 and ("Creature" in types or "removal" in tags):
            projected = self.pool_metrics["early_plays"] * (
                self.TOTAL_PICKS / max(1, len(self.pool))
            )
            if projected < self.TARGET_EARLY_PLAYS:
                return (
                    (
                        1.0 + min(0.5, (self.TARGET_EARLY_PLAYS - projected) * 0.15),
                        "Critical: Needs 2-Drops",
                    )
                    if pack >= 2
                    else (1.1, "Curve Foundation")
                )
        return 1.0, ""

    def _calculate_castability_v5(
        self, card: Dict, pack: int, pick: int, z_score: float
    ) -> Tuple[float, str]:
        top_2_lane = self.main_colors[:2]

        off_color = off_color_requirements(card, top_2_lane)
        is_on_lane = not off_color
        # Without a printed cost the pip count is unknown; keep the one-pip guess.
        off_color_pips = len(off_color) if card.get("mana_cost") else min(1, len(off_color))

        # Pack 1 has no off-color penalty: the lane is still forming.
        if pack == 1:
            return 1.0, ""

        if not is_on_lane:
            if (
                pack >= 2
                and off_color_pips >= 2
                and self.pool_metrics["fixing_count"] < 2
            ):
                return 0.01, self.DOUBLE_PIP_REASON

            # AND across symbols, OR within each hybrid symbol. A payable
            # hybrid elsewhere cannot excuse an unrelated solid off-color pip.
            has_specific_fixing = all(
                any(self.fixing_map.get(c, 0) > 0 for c in options)
                for options in off_color
            )

            is_premium_removal = "removal" in card.get("tags", []) and z_score >= 1.0

            # Allow premium 1-for-1s to be splashed just like game-winning bombs
            if z_score >= self.BOMB_Z_SCORE or is_premium_removal:
                if off_color_pips == 1:
                    if has_specific_fixing or self.pool_metrics["fixing_count"] >= (
                        4 if pack == 3 else 3
                    ):
                        reason = (
                            "Bomb Splash"
                            if z_score >= self.BOMB_Z_SCORE
                            else "Premium Removal Splash"
                        )
                        return (0.35 if pack == 3 else 0.45), reason
                elif (
                    off_color_pips == 2
                    and get_functional_cmc(card) >= 5
                    and z_score >= self.BOMB_Z_SCORE
                ):
                    if self.pool_metrics["fixing_count"] >= 4:
                        return 0.30, "Greedy Bomb Splash"

            if off_color_pips == 1 and has_specific_fixing:
                return 0.3, "Splashable"

            return 0.01 if pack == 3 else 0.05, "Off-Color"
        return 1.0, ""

    def _wheel_chance(
        self,
        card: Dict,
        pick: int,
        rank_in_pack: int,
        pack_size: int = None,
        cards_per_pick: int = 1,
        number_of_players: int = 8,
    ) -> float:
        # These ALSA curves assume eight-player, one-card picks.
        # Pick-Two/custom pods need a separately calibrated model; pack-return
        # tracking still works, but don't display a misleading percentage.
        if cards_per_pick != 1 or number_of_players != 8:
            return 0.0
        # A pack comes back after 8 picks, so it needs 9+ cards now. Pick alone
        # isn't enough: 13- and 14-card packs can't wheel from picks 6 and 7.
        if pick >= 9 or (pack_size is not None and pack_size < 9):
            return 0.0
        try:
            alsa = float(
                card.get("deck_colors", {}).get("All Decks", {}).get("alsa", 0.0)
            )
            if alsa <= pick:
                return 0.0
            coeffs = constants.WHEEL_COEFFICIENTS[min(pick - 1, 5)]
            context_prob = float(np.polyval(coeffs, alsa))
            if rank_in_pack == 0:
                context_prob *= 0.10
            elif rank_in_pack <= 2:
                context_prob *= 0.40
            return max(0.0, min(100.0, context_prob))
        except:
            return 0.0

    def _calculate_weighted_score(self, card: Dict, pick_number: int) -> float:
        try:
            stats = card.get("deck_colors", {})
            global_wr = float(stats.get("All Decks", {}).get("gihwr", 0.0))
            ramp_pick = min(pick_number, self.ARCH_RAMP_PICKS)
            arch_weight = (
                self.ARCH_WEIGHT_START
                + (ramp_pick / self.ARCH_RAMP_PICKS) * self.ARCH_WEIGHT_RAMP
            )
            arch_stats = stats.get(self.main_archetype, {})
            arch_wr = float(arch_stats.get("gihwr", global_wr))

            samples = int(arch_stats.get("samples", 0))

            blended_wr = (
                (global_wr * (1.0 - arch_weight)) + (arch_wr * arch_weight)
                if (arch_wr > 0 and samples >= 10)
                else global_wr
            )

            return self._score_from_wr(blended_wr)
        except:
            return 0.0

    def _score_from_wr(self, wr: float) -> float:
        """A win rate on the score scale: 50 at the format's mean, 15 points per SD."""
        return max(
            0.0,
            50.0 + ((wr - self.global_mean) / max(0.1, self.global_std)) * 15.0,
        )
