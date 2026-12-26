"""
src/limited_sets.py
Metadata management for Magic sets and 17Lands compatibility.
"""

import datetime
import json
import re
import ssl
import time
import os
import urllib.request
from functools import cached_property
import certifi
from typing import Dict, List, Tuple
from pydantic import BaseModel, Field
from src import constants
from src.logger import create_logger
from src.constants import APPLICATION_VERSION, BASE_DIR

logger = create_logger()

LIMITED_SETS_VERSION = 7
TOTAL_SCRYFALL_SETS = 50
DATE_SHIFT_OFFSET_DAYS = -30
CACHE_DURATION_SECONDS = 86400

TEMP_FOLDER = os.path.join(BASE_DIR, "Temp")
if not os.path.exists(TEMP_FOLDER):
    try:
        os.makedirs(TEMP_FOLDER)
    except Exception:
        pass
TEMP_LIMITED_SETS = os.path.join(TEMP_FOLDER, "temp_set_list.json")

REPLACE_PHRASE_LATEST = "{LATEST}"
REPLACE_PHRASE_DATE_SHIFT = "{DATESHIFT}"
START_DATE_DEFAULT = "2019-01-01"

# Headers to prevent HTTP 400/403 errors from Scryfall/17Lands
# Scryfall requires a User-Agent and accepts application/json
USER_AGENT = f"MTGADraftTool/{APPLICATION_VERSION}"
ACCEPT = "application/json;q=0.9,*/*;q=0.8"
API_HEADERS = {
    "User-Agent": USER_AGENT,
    "Accept": ACCEPT,
}


class _SetFilters(BaseModel):
    """Fields required for a complete 17Lands set-list response."""

    expansions: List[str] = Field(min_length=1)
    start_dates: Dict[str, str] = Field(min_length=1)
    formats_by_expansion: Dict[str, List[str]] = Field(min_length=1)


class SetInfo(BaseModel):
    arena: List[str] = Field(default_factory=list)
    scryfall: List[str] = Field(default_factory=list)
    seventeenlands: List[str] = Field(default_factory=list)
    formats: List[str] = Field(default_factory=list)
    set_code: str = ""
    start_date: str = START_DATE_DEFAULT


class SpecialEvent(BaseModel):
    label: str = ""
    type: str = ""
    set_code: str = ""
    keywords: List[str] = Field(default_factory=list)
    number_of_players: int = 8


class SetDictionary(BaseModel):
    version: int = 0
    latest_set: str = ""
    data: Dict[str, SetInfo] = Field(default_factory=dict)
    special_events: List[SpecialEvent] = [
        SpecialEvent(
            label="OpenDay1",
            type="Sealed",
            set_code=REPLACE_PHRASE_LATEST,
            keywords=["ArenaOpen", "Day1"],
        ),
        SpecialEvent(
            label="OpenDay2",
            type="PremierDraft",
            set_code=REPLACE_PHRASE_LATEST,
            keywords=["ArenaOpen", "Day2"],
        ),
        SpecialEvent(
            label="QualSealed",
            type="Sealed",
            set_code=REPLACE_PHRASE_LATEST,
            keywords=["Qualifier"],
        ),
        SpecialEvent(
            label="QualDraft",
            type="PremierDraft",
            set_code=REPLACE_PHRASE_LATEST,
            keywords=["Qualifier", "Draft"],
        ),
    ]


def shift_date(start_date, shifted_days, string_format, next_dow=None):
    try:
        shifted_date = start_date + datetime.timedelta(days=shifted_days)
        if next_dow is not None and (0 <= next_dow <= 6):
            shifted_date += datetime.timedelta((next_dow - shifted_date.weekday()) % 7)
        return shifted_date, (
            shifted_date.strftime(string_format) if string_format else ""
        )
    except Exception as error:
        logger.error(error)
        return datetime.date.min, ""


class LimitedSets:
    def __init__(self, sets_file_location: str = TEMP_LIMITED_SETS):
        self.sets_file_location = sets_file_location
        self.limited_sets = SetDictionary()
        self.sets_scryfall = SetDictionary()
        self.sets_17lands = SetDictionary()

    @cached_property
    def context(self) -> ssl.SSLContext:
        """Loading the certificates is slow, so wait until a request needs them."""
        return ssl.create_default_context(cafile=certifi.where())

    def retrieve_limited_sets(self) -> SetDictionary:
        self.limited_sets, _ = self.read_sets_file()
        if self.limited_sets.data and self._is_cache_valid():
            logger.info("Using cached set list.")
        else:
            logger.info("Fetching new set list from network.")
            self.retrieve_17lands_sets()
            self.retrieve_scryfall_sets()
            if self.sets_17lands.data and self.sets_scryfall.data:
                self.limited_sets = self.__append_limited_sets(self.limited_sets)
                self.write_sets_file(self.limited_sets)
            else:
                # Preserve both the cached list and its age for the next startup.
                logger.warning("Set list fetch failed. Retrying on the next start.")

        self.__substitute_strings()
        return self.limited_sets

    def _is_cache_valid(self) -> bool:
        if not os.path.exists(self.sets_file_location):
            return False
        try:
            return (
                time.time() - os.path.getmtime(self.sets_file_location)
            ) < CACHE_DURATION_SECONDS
        except Exception:
            return False

    def retrieve_scryfall_sets(self, retries: int = 2, wait: int = 2) -> SetDictionary:
        self.sets_scryfall = SetDictionary()

        while retries:
            try:
                # Each attempt starts at page one with its own results.
                sets = SetDictionary()
                url = "https://api.scryfall.com/sets"
                while True:
                    req = urllib.request.Request(url, headers=API_HEADERS)
                    url_data = urllib.request.urlopen(
                        req, context=self.context, timeout=5
                    ).read()
                    page = json.loads(url_data)
                    self.__process_scryfall_sets(page["data"], sets)
                    if not page["has_more"]:
                        break
                    url = page["next_page"]
                self.sets_scryfall = sets
                break
            except Exception as error:
                logger.error(f"limited_sets.retrieve_scryfall_sets - {error}")
                retries -= 1
                if retries:
                    time.sleep(wait)
        return self.sets_scryfall

    def retrieve_17lands_sets(self, retries: int = 2, wait: int = 2) -> SetDictionary:
        self.sets_17lands = SetDictionary()
        url = "https://www.17lands.com/data/filters"

        while retries:
            try:
                req = urllib.request.Request(url, headers=API_HEADERS)
                url_data = urllib.request.urlopen(
                    req, context=self.context, timeout=5
                ).read()
                filters = _SetFilters.model_validate_json(url_data)
                self.sets_17lands = self.__process_17lands_sets(filters)
                break
            except Exception as error:
                logger.error(f"limited_sets.retrieve_17lands_sets - {error}")
                retries -= 1
                if retries:
                    time.sleep(wait)
        return self.sets_17lands

    def read_sets_file(self) -> Tuple[SetDictionary, bool]:
        temp_sets = SetDictionary(version=LIMITED_SETS_VERSION)
        success = False
        try:
            with open(self.sets_file_location, "r", encoding="utf-8") as f:
                json_data = json.loads(f.read())
            sets_object = SetDictionary.model_validate(json_data)
            if sets_object.version < LIMITED_SETS_VERSION:
                return temp_sets, success

            for name, info in sets_object.data.items():
                if "Cube" in name:
                    info.set_code = name.replace(" ", "").upper()
                elif not info.set_code:
                    info.set_code = name.split(" ")[0].upper()

            temp_sets = sets_object
            success = True
        except Exception:
            pass
        return temp_sets, success

    def write_sets_file(self, sets_object: SetDictionary) -> bool:
        try:
            sets_object.version = LIMITED_SETS_VERSION
            with open(self.sets_file_location, "w", encoding="utf-8") as file:
                json.dump(sets_object.model_dump(), file, indent=4)
            return True
        except Exception as e:
            logger.error(f"Failed to write sets file: {e}")
            return False

    def __append_limited_sets(self, read_sets: SetDictionary) -> SetDictionary:
        temp_dict = SetDictionary(
            version=LIMITED_SETS_VERSION, latest_set=self.sets_17lands.latest_set
        )
        alchemy_sets = {}
        matched_codes = set()

        for set_name, set_fields in self.sets_scryfall.data.items():
            set_code = set_fields.seventeenlands[0]
            if set_code in self.sets_17lands.data:
                if re.match(r"^Y\d{2}[A-Za-z]{3}$", set_code):
                    alchemy_sets[set_name] = self.sets_17lands.data[set_code]
                else:
                    temp_dict.data[set_name] = self.sets_17lands.data[set_code]
                matched_codes.add(set_code)
            else:
                # Include Scryfall sets even if 17Lands doesn't have them yet
                # This allows users to download local Arena card data on Day 1
                # to view card text, tooltips, and sync Tier Lists!
                temp_dict.data[set_name] = set_fields

        for set_code, set_fields in self.sets_17lands.data.items():
            if set_code not in matched_codes:
                if re.match(r"^Y\d{2}[A-Za-z]{3}$", set_code):
                    alchemy_sets[set_code] = set_fields
                else:
                    temp_dict.data[set_code] = set_fields

        # Keep hand-added sets and bonus sheet mappings. Older partial downloads
        # and Day 1 entries may lack metadata that 17Lands now supplies.
        for name, cached in read_sets.data.items():
            temp_dict.data[name] = cached
            if not cached.seventeenlands:
                continue
            fresh = self.sets_17lands.data.get(cached.seventeenlands[0])
            if not fresh:
                continue
            # Older caches froze Cube's rolling date on the day of the download.
            if (
                cached.start_date in ("", START_DATE_DEFAULT)
                or fresh.start_date == REPLACE_PHRASE_DATE_SHIFT
            ):
                cached.start_date = fresh.start_date
            if not cached.formats:
                cached.formats = fresh.formats
            # read_sets_file guesses the first word when a code is missing.
            if cached.set_code == name.split(" ")[0].upper():
                cached.set_code = fresh.set_code
        temp_dict.data.update(alchemy_sets)
        return temp_dict

    @staticmethod
    def __process_17lands_sets(filters: _SetFilters) -> SetDictionary:
        # Let parsing errors reach the retry loop before publishing any entries.
        sets = SetDictionary()
        for card_set in filters.expansions:
            set_code = (
                card_set.replace(" ", "").upper()
                if "Cube" in card_set
                else card_set.split(" ")[0].upper()
            )
            info = SetInfo(
                arena=[constants.SET_SELECTION_ALL],
                seventeenlands=[card_set],
                set_code=set_code,
            )
            if card_set in filters.start_dates:
                info.start_date = (
                    REPLACE_PHRASE_DATE_SHIFT
                    if "Cube" in card_set
                    else filters.start_dates[card_set].split("T")[0]
                )
            if card_set in filters.formats_by_expansion:
                formats = filters.formats_by_expansion[card_set]
                info.formats = [
                    x for x in formats if x in constants.LIMITED_TYPE_LIST
                ] + [x for x in constants.LIMITED_TYPE_LIST if x not in formats]
            sets.data[card_set] = info
        if sets.data:
            sets.latest_set = next(iter(sets.data.values())).set_code
        return sets

    def __process_scryfall_sets(self, data: List[Dict], sets: SetDictionary):
        for card_set in data:
            if len(sets.data) >= TOTAL_SCRYFALL_SETS:
                break
            set_type = card_set["set_type"]
            if set_type not in constants.SUPPORTED_SET_TYPES:
                continue
            if set_type == constants.SET_TYPE_MASTERS and not card_set["digital"]:
                continue
            set_name, set_code = card_set["name"], card_set["code"]
            if set_type == constants.SET_TYPE_ALCHEMY:
                sets.data[set_name] = self.__process_scryfall_sets_alchemy(
                    set_code, card_set
                )
            else:
                sets.data[set_name] = SetInfo(
                    arena=[constants.SET_SELECTION_ALL],
                    seventeenlands=[set_code.upper()],
                )

    def __process_scryfall_sets_alchemy(self, set_code: str, data: Dict) -> SetInfo:
        if ("parent_set_code" in data) and ("block_code" in data):
            return SetInfo(
                arena=[constants.SET_SELECTION_ALL],
                seventeenlands=[
                    f"{data['block_code'].upper()}{data['parent_set_code'].upper()}"
                ],
            )
        elif ("block_code" in data) and (
            re.findall(r"^[yY]\d{2}$", data["block_code"])
        ):
            parent_code = re.findall(r"^[yY](\w{3})$", set_code)
            if parent_code:
                return SetInfo(
                    arena=[constants.SET_SELECTION_ALL],
                    seventeenlands=[
                        f"{data['block_code'].upper()}{parent_code[0].upper()}"
                    ],
                )
        return SetInfo(
            arena=[constants.SET_SELECTION_ALL], seventeenlands=[set_code.upper()]
        )

    def __substitute_strings(self):
        latest = self.limited_sets.latest_set
        for event in self.limited_sets.special_events:
            if event.set_code == REPLACE_PHRASE_LATEST and latest:
                event.set_code = latest

        for data in self.limited_sets.data.values():
            if data.start_date == REPLACE_PHRASE_DATE_SHIFT:
                data.start_date = str(
                    shift_date(
                        datetime.date.today(), DATE_SHIFT_OFFSET_DAYS, "%Y-%m-%d"
                    )[1]
                )
