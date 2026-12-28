"""
src/seventeenlands.py
Professional, Rate-Limited 17Lands Client.
"""

import requests
import time
import os
import json
import logging
import tempfile
import math
from typing import List, Dict, Any, Optional
from src.utils import average_pick, is_cache_stale, normalize_color_string, sanitize_card_name
from src.constants import BASE_DIR, TIME_PERIOD_DEFAULT, TIME_PERIOD_RECENT_PICKS

logger = logging.getLogger(__name__)


class Seventeenlands:
    URL_BASE = "https://www.17lands.com"
    HEADERS = {
        "User-Agent": "MTGADraftTool/3.38 (Educational Tool; https://github.com/unrealities/MTGA_Draft_17Lands)"
    }
    CACHE_DIR = os.path.join(BASE_DIR, "Temp", "RawCache")
    ARCHETYPES = ["All", "WU", "UB", "BR", "RG", "WG", "WB", "UR", "BG", "WR", "UG"]

    def __init__(self):
        self.session = requests.Session()
        self.session.headers.update(self.HEADERS)
        try:
            os.makedirs(self.CACHE_DIR, exist_ok=True)
        except OSError as error:
            logger.warning("Could not create 17Lands cache directory: %s", error)

    @staticmethod
    def _unwrap_card_payload(payload) -> List[Dict]:
        """/api/card_data wraps the card list in {copyright, notes, data};
        older responses/caches are a bare list. Accept both."""
        if isinstance(payload, dict):
            payload = payload.get("data")
        if not isinstance(payload, list) or any(
            not isinstance(card, dict) for card in payload
        ):
            raise ValueError("Invalid 17Lands card data: expected a list of card objects")
        # Validate every row before caching or mutating a caller's ratings.
        # Missing/null statistics are legitimate for cards with few games.
        numeric_fields = (
            "ever_drawn_win_rate", "opening_hand_win_rate", "win_rate",
            "never_drawn_win_rate", "drawn_win_rate", "avg_seen", "avg_pick",
            "drawn_improvement_win_rate", "ever_drawn_game_count", "drawn_game_count",
        )
        for card in payload:
            if not isinstance(card.get("name"), str) or not card["name"].strip():
                raise ValueError("Invalid 17Lands card data: missing card name")
            for field in ("url", "url_back"):
                if card.get(field) is not None and not isinstance(card[field], str):
                    raise ValueError(f"Invalid 17Lands card data: {field} must be text")
            for field in numeric_fields:
                value = card.get(field)
                if value is None:
                    continue
                try:
                    number = float(value)
                    valid = not isinstance(value, bool) and math.isfinite(number)
                    if field.endswith("game_count"):
                        valid = valid and number >= 0 and number.is_integer()
                        int(value)  # Must also support the consumer's integer conversion.
                except (ValueError, TypeError, OverflowError):
                    valid = False
                if not valid:
                    raise ValueError(f"Invalid 17Lands card data: invalid {field}")
        return payload

    def download_set_data(
        self,
        set_code: str,
        draft_format: str,
        time_period: str,
        colors: List[str] = None,
        user_group: str = "All",
        progress_callback=None,
    ) -> Dict[str, Any]:
        """
        Builds a full multi-archetype dataset.
        """
        master_card_map = {}
        target_colors = colors if colors else self.ARCHETYPES

        start_time = time.time()

        for i, color in enumerate(target_colors):
            pct = int((i / len(target_colors)) * 100)

            if progress_callback:
                elapsed = time.time() - start_time
                if i > 0:
                    # Calculate rolling average time per request
                    avg_time = elapsed / i
                    rem_time = avg_time * (len(target_colors) - i)
                else:
                    # Initial guess: ~1.5s delay + ~0.5s network time per archetype
                    rem_time = 2.0 * len(target_colors)

                rem_mins = int(rem_time // 60)
                rem_secs = int(rem_time % 60)
                eta_str = f"{rem_mins}m {rem_secs}s" if rem_mins > 0 else f"{rem_secs}s"

                msg = f"Downloading '{color}' ({i + 1}/{len(target_colors)}) - {pct}% [ETA: {eta_str}]"
                progress_callback(msg, pct)

            # Fetch raw data (from cache or network)
            raw_data, from_cache = self._fetch_archetype_with_cache(
                set_code, draft_format, time_period, color, user_group
            )

            # Process into master map
            self._process_archetype_data(color, raw_data, master_card_map)

            # Throttle ONLY if we actually hit the network, otherwise blast through cache!
            if not from_cache:
                time.sleep(1.5)

        if time_period == TIME_PERIOD_DEFAULT and {"All", "All Decks"} & set(target_colors):
            self._use_recent_picks(set_code, draft_format, user_group, master_card_map)

        if progress_callback:
            progress_callback("Finalizing Dataset...", 100)

        return master_card_map

    def _use_recent_picks(
        self, set_code: str, draft_format: str, user_group: str, card_map: Dict
    ):
        """Replaces the all-time average picks with last week's, in place.

        How early cards go changes during a set, so last week's average pick
        predicts the next picks much better. Win rates stay all-time: a single
        week has too few games. 17Lands leaves out the average pick of a card
        picked fewer than 200 times in the week; it keeps its all-time one, and
        so does a card whose weekly one is invalid.
        """
        try:
            recent, _ = self._fetch_archetype_with_cache(
                set_code, draft_format, TIME_PERIOD_RECENT_PICKS, "All Decks", user_group
            )
        except (requests.RequestException, ValueError) as error:
            logger.warning("Keeping all-time average picks: %s", error)
            return
        for card in recent:
            stats = (
                card_map.get(sanitize_card_name(card["name"]), {})
                .get("deck_colors", {})
                .get("All Decks")
            )
            pick = average_pick(card.get("avg_pick"))
            if stats and pick:
                stats["ata"] = pick

    def _fetch_archetype_with_cache(
        self,
        set_code: str,
        draft_format: str,
        time_period: str,
        color: str,
        user_group: str = "All",
    ):
        """Retrieves data from 17Lands, prioritizing the local raw cache."""
        ug_label = user_group if user_group and user_group != "All" else "All"

        # The _v2 marker skips cache files fetched from the retired
        # /card_ratings/data route, which served degraded data.
        cache_name = (
            f"{set_code}_{draft_format}_{time_period}_{color}_{ug_label}_v2.json".lower()
        )

        cache_path = os.path.join(self.CACHE_DIR, cache_name)

        try:
            if not is_cache_stale(cache_path, hours=12):
                with open(cache_path, "r", encoding="utf-8") as f:
                    cached_data = self._unwrap_card_payload(json.load(f))
                    # Do not use cache if it's an empty array (meaning 17Lands had no data yesterday)
                    if cached_data and len(cached_data) > 0:
                        logger.info(f"Using cached 17Lands data for {cache_name}")
                        return cached_data, True
        except (OSError, ValueError) as error:
            logger.warning("Ignoring unusable 17Lands cache %s: %s", cache_name, error)

        # Build URL. Card ratings live at /api/card_data with an `event_type`
        # param and a time_period preset (ALL_TIME, LATEST_EVENT, ...). The old
        # /card_ratings/data route still answers 200 but ignores the colors and
        # time_period filters, so it must not be used.
        #
        # `expansion` is matched case-sensitively by 17Lands and must be sent
        # exactly as listed by /data/filters. Regular sets are already
        # uppercase codes, but 'Cube - Powered', 'Cube', 'Cube - Planar',
        # 'Chaos', 'Ravnica' and 'Remix - Artifacts' are not; uppercasing them
        # returns 200 with an empty list (and '0 cards matched' in the UI).
        url = (
            f"{self.URL_BASE}/api/card_data?expansion={set_code}"
            f"&event_type={draft_format}&time_period={time_period}"
        )
        if color != "All" and color != "All Decks":
            url += f"&colors={color}"
        if user_group and user_group != "All":
            url += f"&user_group={user_group}"

        response = self.session.get(url, timeout=30)
        response.raise_for_status()
        data = self._unwrap_card_payload(response.json())

        # Only save to cache if we actually received data
        if data and len(data) > 0:
            temp_path = None
            try:
                fd, temp_path = tempfile.mkstemp(dir=self.CACHE_DIR)
                with os.fdopen(fd, "w", encoding="utf-8") as f:
                    json.dump(data, f)
                os.replace(temp_path, cache_path)
            except OSError as error:
                logger.warning("Could not save 17Lands cache %s: %s", cache_name, error)
            finally:
                if temp_path and os.path.exists(temp_path):
                    try:
                        os.remove(temp_path)
                    except OSError as error:
                        logger.warning("Could not remove temporary cache file: %s", error)

        return data, False

    def _process_archetype_data(
        self, color_key: str, raw_list: List[Dict], card_map: Dict
    ):
        internal_color_key = (
            "All Decks" if color_key == "All" or color_key == "All Decks" else color_key
        )

        for card in raw_list:
            name = card.get("name")
            if not name:
                continue

            name = sanitize_card_name(name)

            if name not in card_map:
                card_map[name] = {
                    "name": name,
                    "image": self._extract_images(card),
                    "deck_colors": {},
                }

            card_map[name]["deck_colors"][internal_color_key] = {
                "gihwr": round(float(card.get("ever_drawn_win_rate") or 0) * 100, 2),
                "ohwr": round(float(card.get("opening_hand_win_rate") or 0) * 100, 2),
                "gpwr": round(float(card.get("win_rate") or 0) * 100, 2),
                "gnswr": round(float(card.get("never_drawn_win_rate") or 0) * 100, 2),
                "gdwr": round(float(card.get("drawn_win_rate") or 0) * 100, 2),
                "alsa": round(float(card.get("avg_seen") or 0), 2),
                "ata": round(float(card.get("avg_pick") or 0), 2),
                "iwd": round(
                    float(card.get("drawn_improvement_win_rate") or 0) * 100, 2
                ),
                "samples": int(card.get("ever_drawn_game_count") or 0),
            }

    def _extract_images(self, card_data: Dict) -> List[str]:
        imgs = []
        for f in ["url", "url_back"]:
            val = card_data.get(f)
            if val:
                imgs.append(
                    f"{self.URL_BASE}{val}" if val.startswith("/static") else val
                )
        return imgs

    def get_draft_record(self, draft_id: str) -> Optional[Dict[str, Any]]:
        """
        Anonymously queries 17Lands using the MTGA Draft ID to fetch the user's actual match record.
        """
        if not draft_id:
            return None

        # 17Lands strips the hyphens from the MTGA UUID
        clean_id = draft_id.replace("-", "")
        url = f"{self.URL_BASE}/data/details?draft_id={clean_id}"

        try:
            response = self.session.get(url, timeout=5)
            if response.status_code == 200:
                data = response.json()
                # If 'wins' is present, the draft was tracked by 17Lands
                if data.get("wins") is not None:
                    data["url"] = f"{self.URL_BASE}/draft/{clean_id}"
                    return data
        except Exception as e:
            logger.debug(f"Failed to fetch 17Lands draft record for {clean_id}: {e}")

        return None

    def download_color_ratings(
        self,
        set_code,
        draft,
        time_period,
        user_group,
        threshold=5000,
        color_filter=None,
    ):
        """Retrieves general color performance data."""
        params = {
            "expansion": set_code,
            "event_type": draft,
            "time_period": time_period,
            "combine_splash": True,
        }
        if user_group and user_group.lower() != "all":
            params["user_group"] = user_group

        url = f"{self.URL_BASE}/color_ratings/data"
        response = self.session.get(url, params=params, timeout=30)

        if response.status_code == 429:
            raise Exception(
                "Rate Limited (HTTP 429). You are requesting data too fast."
            )
        if response.status_code == 403:
            raise Exception(
                "Access Denied (HTTP 403). 17Lands is blocking the request."
            )

        response.raise_for_status()
        data = response.json()

        results, game_count = self._process_color_ratings(data, color_filter, threshold)
        return results, game_count

    def _process_color_ratings(self, data, color_filter, threshold=5000):
        results = {}
        game_count = 0
        for entry in data:
            if entry.get("is_summary"):
                game_count = entry.get("games", 0)

            color_key = entry.get("short_name")
            if not color_key:
                color_name = entry.get("color_name", "")
                if "All Decks" in color_name:
                    color_key = "All Decks"
                else:
                    import re

                    match = re.search(r"\((.*?)\)", color_name)
                    if match:
                        color_key = match.group(1)

            if color_key:
                normalized_key = normalize_color_string(color_key)
                if not color_filter or normalized_key in color_filter:
                    games = entry.get("games", 0)
                    if games >= threshold:
                        wins = entry.get("wins", 0)
                        winrate = (wins / games) * 100 if games > 0 else 0.0
                        results[normalized_key] = round(winrate, 1)
        return results, game_count

    # RESTORED LEGACY METHOD
    def download_card_ratings(
        self, set_code, color, draft, time_period, user_group, card_data
    ):
        """
        Legacy method to populate a card dictionary with 17Lands data.
        Restored to prevent potential regressions in flows relying on it.
        """
        params = {
            "expansion": set_code,
            "event_type": draft,
            "time_period": time_period,
            "colors": color if color != "All Decks" else None,
        }

        if user_group and user_group.lower() != "all":
            params["user_group"] = user_group

        url = f"{self.URL_BASE}/api/card_data"
        response = self.session.get(url, params=params, timeout=30)
        response.raise_for_status()
        data = self._unwrap_card_payload(response.json())
        self.process_card_ratings(color, data, card_data)

    def process_card_ratings(self, color, data, card_data):
        from src import constants

        for card in data:
            name = card.get("name")
            if not name:
                continue

            name = sanitize_card_name(name)

            if name not in card_data:
                card_data[name] = {
                    constants.DATA_SECTION_IMAGES: [],
                    constants.DATA_SECTION_RATINGS: [],
                }

            if "url" in card and card["url"]:
                img = card["url"]
                if img.startswith("/static"):
                    img = f"{self.URL_BASE}{img}"
                if img not in card_data[name][constants.DATA_SECTION_IMAGES]:
                    card_data[name][constants.DATA_SECTION_IMAGES].append(img)

            entry = {
                constants.DATA_FIELD_GIHWR: float(
                    card.get("ever_drawn_win_rate") or 0.0
                )
                * 100,
                constants.DATA_FIELD_ALSA: float(card.get("avg_seen") or 0.0),
                constants.DATA_FIELD_IWD: float(
                    card.get("drawn_improvement_win_rate") or 0.0
                )
                * 100,
                constants.DATA_FIELD_NGD: int(card.get("drawn_game_count") or 0),
                constants.DATA_FIELD_OHWR: float(
                    card.get("opening_hand_win_rate") or 0.0
                )
                * 100,
                constants.DATA_FIELD_GPWR: float(card.get("win_rate") or 0.0) * 100,
            }
            card_data[name][constants.DATA_SECTION_RATINGS].append({color: entry})

    def build_card_ratings_url(self, set_code, draft, time_period, user_group, color):
        base = f"{self.URL_BASE}/api/card_data?expansion={set_code}&event_type={draft}&time_period={time_period}"
        if user_group and user_group != "All":
            base += f"&user_group={user_group}"
        if color and color != "All Decks":
            base += f"&colors={color}"
        return base
