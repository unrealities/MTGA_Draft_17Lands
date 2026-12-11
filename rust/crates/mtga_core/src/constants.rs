//! Port of `src/constants.py`.
//!
//! Names match the Python module exactly. Python dicts become ordered slices of
//! pairs (`&[(K, V)]`, insertion order preserved); use [`lookup`] /
//! [`reverse_lookup`] to query them. The bulk of this file was generated from the
//! Python module, so re-check it against `src/constants.py` when upstream changes.
//!
//! Skipped on purpose (not portable or not wanted):
//! - `get_base_dir`, `get_resource_dir`, `BASE_DIR`, `RESOURCE_DIR` and every
//!   path built from them (`DRAFT_LOG_FOLDER`, `SETS_FOLDER`, `TEMP_*`): they
//!   depend on PyInstaller's `sys.frozen`; the Rust app decides its data
//!   directory itself.
//! - `LOCAL_DATA_FOLDER_PATH_LINUX`: computed by globbing the home directory at
//!   import time; belongs in the `file_extractor` port (built from
//!   [`STEAM_ROOTS_LINUX`], [`WINE_PREFIXES_LINUX`] and the `*_TAIL` constants).
//! - Windows only: `LOCAL_DATA_FOLDER_PATH_WINDOWS*`, `LOG_LOCATION_WINDOWS`,
//!   `WINDOWS_DRIVES`, `WINDOWS_PROGRAM_FILES`, and `PLATFORM_LOG_DICT` (which
//!   mixes in the Windows path).
//! - Tk/UI only: `FONT_*`, `TABLE_STYLE`, the `*_ROW_COLOR_*` tags,
//!   `ROW_TAGS_*`, `STATS_HEADER_CONFIG`, `TABLE_PROPORTIONS`.
//!
//! Path constants built with `os.path.join` use `/` here (Linux and macOS only).

use std::borrow::Borrow;

pub const APPLICATION_VERSION: &str = "4.35";
pub const OLD_APPLICATION_VERSION: &str = "4.22";
pub const PREVIOUS_APPLICATION_VERSION: &str = "0434";
pub const BASIC_LANDS: &[&str] = &[
    "Island",
    "Mountain",
    "Swamp",
    "Plains",
    "Forest",
    "Snow-Covered Island",
    "Snow-Covered Mountain",
    "Snow-Covered Swamp",
    "Snow-Covered Plains",
    "Snow-Covered Forest",
    "Wastes",
];
pub const CARD_COLOR_SYMBOL_WHITE: &str = "W";
pub const CARD_COLOR_SYMBOL_BLACK: &str = "B";
pub const CARD_COLOR_SYMBOL_BLUE: &str = "U";
pub const CARD_COLOR_SYMBOL_RED: &str = "R";
pub const CARD_COLOR_SYMBOL_GREEN: &str = "G";
pub const CARD_COLOR_SYMBOL_NONE: &str = "NC";
pub const CARD_COLORS: &[&str] = &["W", "U", "B", "R", "G"];
pub const CARD_COLOR_LABEL_WHITE: &str = "White";
pub const CARD_COLOR_LABEL_BLACK: &str = "Black";
pub const CARD_COLOR_LABEL_BLUE: &str = "Blue";
pub const CARD_COLOR_LABEL_RED: &str = "Red";
pub const CARD_COLOR_LABEL_GREEN: &str = "Green";
pub const CARD_COLOR_LABEL_NC: &str = "NC";
pub const COLOR_WIN_RATE_GAME_COUNT_THRESHOLD_DEFAULT: i32 = 500;
pub const LIMITED_TYPE_UNKNOWN: i32 = 0;
pub const LIMITED_TYPE_DRAFT_PREMIER_V1: i32 = 1;
pub const LIMITED_TYPE_DRAFT_PREMIER_V2: i32 = 2;
pub const LIMITED_TYPE_DRAFT_QUICK: i32 = 3;
pub const LIMITED_TYPE_DRAFT_TRADITIONAL: i32 = 4;
pub const LIMITED_TYPE_SEALED: i32 = 5;
pub const LIMITED_TYPE_SEALED_TRADITIONAL: i32 = 6;
pub const LIMITED_TYPE_DRAFT_PICK_TWO: i32 = 7;
pub const LIMITED_TYPE_DRAFT_PICK_TWO_TRAD: i32 = 8;
pub const LIMITED_TYPE_DRAFT_PICK_TWO_QUICK: i32 = 9;
pub const LIMITED_TYPE_DRAFT_CONTENDER: i32 = 10;
pub const DATA_FIELD_17LANDS_OHWR: &str = "opening_hand_win_rate";
pub const DATA_FIELD_17LANDS_NGOH: &str = "opening_hand_game_count";
pub const DATA_FIELD_17LANDS_GPWR: &str = "win_rate";
pub const DATA_FIELD_17LANDS_NGP: &str = "game_count";
pub const DATA_FIELD_17LANDS_GIHWR: &str = "ever_drawn_win_rate";
pub const DATA_FIELD_17LANDS_IWD: &str = "drawn_improvement_win_rate";
pub const DATA_FIELD_17LANDS_ALSA: &str = "avg_seen";
pub const DATA_FIELD_17LANDS_GIH: &str = "ever_drawn_game_count";
pub const DATA_FIELD_17LANDS_ATA: &str = "avg_pick";
pub const DATA_FIELD_17LANDS_NGND: &str = "never_drawn_game_count";
pub const DATA_FIELD_17LANDS_GNSWR: &str = "never_drawn_win_rate";
pub const DATA_FIELD_17LANDS_GDWR: &str = "drawn_win_rate";
pub const DATA_FIELD_17LANDS_NGD: &str = "drawn_game_count";
pub const DATA_FIELD_17LANDS_IMAGE: &str = "url";
pub const DATA_FIELD_17LANDS_IMAGE_BACK: &str = "url_back";
pub const DATA_FIELD_GIHWR: &str = "gihwr";
pub const DATA_FIELD_OHWR: &str = "ohwr";
pub const DATA_FIELD_GPWR: &str = "gpwr";
pub const DATA_FIELD_ALSA: &str = "alsa";
pub const DATA_FIELD_IWD: &str = "iwd";
pub const DATA_FIELD_ATA: &str = "ata";
pub const DATA_FIELD_NGP: &str = "ngp";
pub const DATA_FIELD_NGOH: &str = "ngoh";
pub const DATA_FIELD_GIH: &str = "gih";
pub const DATA_FIELD_GNSWR: &str = "gnswr";
pub const DATA_FIELD_NGND: &str = "ngnd";
pub const DATA_FIELD_GDWR: &str = "gdwr";
pub const DATA_FIELD_NGD: &str = "ngd";
pub const DATA_FIELD_WHEEL: &str = "wheel";
pub const DATA_SECTION_IMAGES: &str = "image";
pub const DATA_SECTION_RATINGS: &str = "ratings";
pub const DATA_FIELD_CMC: &str = "cmc";
pub const DATA_FIELD_COLORS: &str = "colors";
pub const DATA_FIELD_NAME: &str = "name";
pub const DATA_FIELD_TYPES: &str = "types";
pub const DATA_FIELD_DECK_COLORS: &str = "deck_colors";
pub const DATA_FIELD_COUNT: &str = "count";
pub const DATA_FIELD_DISABLED: &str = "disabled";
pub const DATA_FIELD_RARITY: &str = "rarity";
pub const DATA_FIELD_MANA_COST: &str = "mana_cost";
pub const DATA_FIELDS_LIST: &[&str] = &[
    "gihwr", "ohwr", "gpwr", "gnswr", "alsa", "ata", "iwd", "ngp", "ngoh", "gih", "ngnd", "gdwr",
    "ngd",
];
pub const DATA_SET_FIELDS: &[&str] = &[
    "gihwr",
    "ohwr",
    "gpwr",
    "alsa",
    "iwd",
    "cmc",
    "colors",
    "name",
    "types",
    "mana_cost",
    "image",
    "deck_colors",
];
pub const FILTER_OPTION_ALL_DECKS: &str = "All Decks";
pub const FILTER_OPTION_AUTO: &str = "Auto";
/// Tab-local color selectors use this to defer to the app-wide deck_filter.
pub const FILTER_OPTION_FOLLOW: &str = "Follow Deck Filter";
/// Auto only switches to a color pair when at least this many distinct cards
/// carry a win rate for it; thinner coverage renders almost every card as '-'.
/// The dropdowns themselves list every pair with a non-zero archetype win rate.
pub const AUTO_FILTER_MIN_CARDS: i32 = 30;
pub const FILTER_OPTION_TIER: &str = "TIER";
pub const FIELD_LABEL_ATA: &str = "ATA: Average Taken At";
pub const FIELD_LABEL_ALSA: &str = "ALSA: Average Last Seen At";
pub const FIELD_LABEL_IWD: &str = "IWD: Improvement When Drawn";
pub const FIELD_LABEL_OHWR: &str = "OHWR: Opening Hand Win Rate";
pub const FIELD_LABEL_GPWR: &str = "GPWR: Games Played Win Rate";
pub const FIELD_LABEL_GIHWR: &str = "GIHWR: Games In Hand Win Rate";
pub const FIELD_LABEL_GNSWR: &str = "GNSWR: Games Not Seen Win Rate";
pub const FIELD_LABEL_COLORS: &str = "COLORS: Card Colors";
pub const FIELD_LABEL_DISABLED: &str = "DISABLED: Remove Column";
pub const FIELD_LABEL_COUNT: &str = "COUNT: Total Card Count";
pub const FIELD_LABEL_WHEEL: &str = "WHEEL: Probability of Wheeling";
pub const FIELD_LABEL_GDWR: &str = "GDWR: Games Drawn Win Rate";
pub const DATA_SET_VERSION_3: f64 = 3.0;
pub const START_DATE_DEFAULT: &str = "2019-01-01";
pub const WIN_RATE_OPTIONS: &[&str] = &["gihwr", "ohwr", "gpwr", "gnswr", "gdwr"];
pub const NON_COLORS_OPTIONS: &[&str] = &[
    "gihwr", "ohwr", "gpwr", "gnswr", "gdwr", "iwd", "alsa", "ata",
];
pub const COLUMN_OPTIONS: &[&str] = &[
    "gihwr", "ohwr", "gpwr", "gnswr", "gdwr", "iwd", "alsa", "ata",
];
pub const COLUMN_FIELD_LABELS: &[(&str, &str)] = &[
    ("gihwr", "GIH WR: Games in Hand Win Rate"),
    ("ohwr", "OH WR: Opening Hand Win Rate"),
    ("gpwr", "GP WR: Games Played Win Rate"),
    ("alsa", "ALSA: Average Last Seen At"),
    ("ata", "ATA: Average Taken At"),
    ("iwd", "IWD: Improvement When Drawn"),
    ("wheel", "WHEEL: Probability of Wheeling"),
    ("colors", "COLORS: Card Colors"),
    ("count", "COUNT: Total Card Count"),
    ("value", "VALUE: Advisor Tactical Score"),
    ("tags", "TAGS: Card Roles"),
];
pub const LABEL_TO_COLUMN_FIELD: &[(&str, &str)] = &[
    ("GIH WR: Games in Hand Win Rate", "gihwr"),
    ("OH WR: Opening Hand Win Rate", "ohwr"),
    ("GP WR: Games Played Win Rate", "gpwr"),
    ("ALSA: Average Last Seen At", "alsa"),
    ("ATA: Average Taken At", "ata"),
    ("IWD: Improvement When Drawn", "iwd"),
    ("WHEEL: Probability of Wheeling", "wheel"),
    ("COLORS: Card Colors", "colors"),
    ("COUNT: Total Card Count", "count"),
    ("VALUE: Advisor Tactical Score", "value"),
    ("TAGS: Card Roles", "tags"),
];
pub const DECK_FILTER_DEFAULT: &str = "Auto";
pub const UI_SIZE_DEFAULT: &str = "100%";
pub const DRAFT_LOG_PREFIX: &str = "DraftLog_";
pub const DRAFT_DETECTION_CATCH_ALL: &[&str] = &["Draft", "draft"];
pub const DRAFT_START_STRING_PREMIER: &str = "[UnityCrossThreadLogger]==> Event_Join ";
pub const DRAFT_PICK_STRING_PREMIER: &str =
    "[UnityCrossThreadLogger]==> Event_PlayerDraftMakePick ";
pub const DRAFT_PICK_STRING_PREMIER_OLD: &str =
    "[UnityCrossThreadLogger]==> Draft.MakeHumanDraftPick ";
pub const DRAFT_PACK_STRING_PREMIER: &str = "[UnityCrossThreadLogger]Draft.Notify ";
pub const DRAFT_START_STRING_QUICK_DRAFT: &str =
    "[UnityCrossThreadLogger]==> BotDraft_DraftStatus ";
pub const DRAFT_PACK_STRING_QUICK: &str = "DraftPack";
pub const DRAFT_PICK_STRING_QUICK: &str = "[UnityCrossThreadLogger]==> BotDraft_DraftPick ";
pub const DRAFT_START_STRINGS: &[&str] = &[
    "[UnityCrossThreadLogger]==> Event_Join ",
    "[UnityCrossThreadLogger]==> BotDraft_DraftStatus ",
];
pub const DATA_SOURCES_NONE: &[(&str, &str)] = &[("None", "")];
pub const DECK_FILTER_FORMAT_NAMES: &str = "Names";
pub const DECK_FILTER_FORMAT_COLORS: &str = "Colors";
pub const DECK_FILTER_FORMAT_SET_NAMES: &str = "Set Names";
pub const DECK_FILTER_FORMAT_LIST: &[&str] = &["Colors", "Names"];
pub const RESULT_FORMAT_WIN_RATE: &str = "Percentage";
pub const RESULT_FORMAT_RATING: &str = "Rating";
pub const RESULT_FORMAT_GRADE: &str = "Grade";
pub const RESULT_FORMAT_LIST: &[&str] = &["Percentage", "Rating", "Grade"];
pub const RESULT_UNKNOWN_STRING: &str = " ";
pub const RESULT_UNKNOWN_VALUE: f64 = 0.0;
pub const LOCAL_DATA_FOLDER_PATH_OSX: &str = "Library/Application Support/com.wizards.mtga";
pub const LOCAL_DATA_FOLDER_PATH_OSX_STEAM: &str =
    "Library/Application Support/Steam/steamapps/common/MTGA/MTGA_Data";
pub const MTGA_STEAM_APPID: &str = "2141910";
/// Steam roots, relative to the home directory.
pub const STEAM_ROOTS_LINUX: &[&str] = &[
    ".local/share/Steam",
    ".steam/steam",
    ".steam/root",
    ".steam/debian-installation",
    ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    "snap/steam/common/.local/share/Steam",
];
/// Non-Steam Wine prefixes, relative to the home directory. Entries are glob
/// patterns: Lutris names the prefix after the install-source slug and Bottles
/// after the user-chosen bottle name, so those components are wildcards. The
/// user directory inside these prefixes is the real login name rather than
/// "steamuser", so callers also glob over drive_c/users/*.
pub const WINE_PREFIXES_LINUX: &[&str] = &[
    ".wine",
    "Games/*",
    ".var/app/com.usebottles.bottles/data/bottles/bottles/*",
];
pub const _STEAM_MTGA_DATA_TAIL: &str = "steamapps/common/MTGA/MTGA_Data";
pub const _WINE_MTGA_DATA_TAIL: &str = "drive_c/Program Files/Wizards of the Coast/MTGA/MTGA_Data";
pub const LOCAL_DOWNLOADS_DATA: &str = "Downloads/Raw";
pub const LOCAL_DATA_FILE_PREFIX_CARDS: &str = "Raw_cards_";
pub const LOCAL_DATA_FILE_PREFIX_DATABASE: &str = "Raw_CardDatabase_";
pub const LOCAL_DATABASE_TABLE_LOCALIZATION: &str = "Localizations_enUS";
pub const LOCAL_DATABASE_TABLE_ENUMERATOR: &str = "Enums";
pub const LOCAL_DATABASE_TABLE_CARDS: &str = "Cards";
pub const LOCAL_DATABASE_LOCALIZATION_COLUMN_ID: &str = "LocId";
pub const LOCAL_DATABASE_LOCALIZATION_COLUMN_FORMAT: &str = "Formatted";
pub const LOCAL_DATABASE_LOCALIZATION_COLUMN_TEXT: &str = "Loc";
pub const LOCAL_DATABASE_ENUMERATOR_COLUMN_ID: &str = "LocId";
pub const LOCAL_DATABASE_ENUMERATOR_COLUMN_TYPE: &str = "Type";
pub const LOCAL_DATABASE_ENUMERATOR_COLUMN_VALUE: &str = "Value";
pub const LOCAL_DATABASE_ENUMERATOR_TYPE_COLOR: &str = "Color";
pub const LOCAL_DATABASE_ENUMERATOR_TYPE_CARD_TYPES: &str = "CardType";
pub const LOCAL_DATABASE_LOCALIZATION_QUERY: &str = "SELECT\n                                            A.LocId, \n                                            A.Formatted, \n                                            A.Loc\n                                        FROM Localizations_enUS A INNER JOIN(\n                                            SELECT \n                                                LocId,\n                                                min(Formatted) AS MIN_FORMAT \n                                            FROM Localizations_enUS \n                                            GROUP BY LocId) \n                                        B ON A.LocId = B.LocId \n                                        AND A.Formatted = B.MIN_FORMAT";
pub const LOCAL_DATABASE_ENUMERATOR_QUERY: &str = "SELECT\n                                        LocId,\n                                        Type,\n                                        Value\n                                      FROM Enums\n                                      WHERE Type \n                                      IN ('Color', \n                                          'CardType', \n                                          'SubType')";
pub const LOCAL_DATABASE_CARDS_QUERY: &str = "SELECT * FROM Cards";
pub const LOCAL_CARDS_KEY_SET: &str = "expansioncode";
pub const LOCAL_CARDS_KEY_DIGITAL_RELEASE_SET: &str = "digitalreleaseset";
pub const LOCAL_CARDS_KEY_GROUP_ID: &str = "grpid";
pub const LOCAL_CARDS_KEY_TOKEN: &str = "istoken";
pub const LOCAL_CARDS_KEY_LINKED_FACES: &str = "linkedfacegrpids";
pub const LOCAL_CARDS_KEY_LINKED_FACE_TYPE: &str = "linkedfacetype";
pub const LOCAL_CARDS_KEY_TYPES: &str = "types";
pub const LOCAL_CARDS_KEY_TITLE_ID: &str = "titleid";
pub const LOCAL_CARDS_KEY_CMC: &str = "cmc";
pub const LOCAL_CARDS_KEY_COLOR_ID: &str = "coloridentity";
pub const LOCAL_CARDS_KEY_CASTING_COST: &str = "oldschoolmanatext";
pub const LOCAL_CARDS_KEY_RARITY: &str = "rarity";
pub const LOCAL_CARDS_KEY_PRIMARY: &str = "isprimarycard";
pub const SET_FILE_SUFFIX: &str = "Data.json";
pub const SCRYFALL_REQUEST_BACKOFF_DELAY_SECONDS: i32 = 5;
pub const SCRYFALL_REQUEST_ATTEMPT_MAX: i32 = 5;
pub const DATASET_DOWNLOAD_RATE_LIMIT_SEC: i32 = 60;
pub const PLATFORM_ID_OSX: &str = "darwin";
pub const PLATFORM_ID_WINDOWS: &str = "win32";
pub const PLATFORM_ID_LINUX: &str = "linux";
pub const LOG_NAME: &str = "Player.log";
pub const LOG_LOCATION_OSX: &str = "Library/Logs/Wizards of the Coast/MTGA/Player.log";
/// Tail of the path once inside a Wine/Proton prefix user directory. Combined
/// with STEAM_ROOTS_LINUX / WINE_PREFIXES_LINUX (defined above with the card-DB
/// constants) by file_extractor.linux_arena_log_locations().
pub const LOG_LOCATION_APPDATA_SUFFIX: &str =
    "AppData/LocalLow/Wizards Of The Coast/MTGA/Player.log";
pub const DEFAULT_GIHWR_AVERAGE: f64 = 0.0;
pub const LIMITED_TYPE_STRING_DRAFT_PREMIER: &str = "PremierDraft";
pub const LIMITED_TYPE_STRING_DRAFT_QUICK: &str = "QuickDraft";
pub const LIMITED_TYPE_STRING_DRAFT_BOT: &str = "BotDraft";
pub const LIMITED_TYPE_STRING_DRAFT_TRAD: &str = "TradDraft";
pub const LIMITED_TYPE_STRING_SEALED: &str = "Sealed";
pub const LIMITED_TYPE_STRING_TRAD_SEALED: &str = "TradSealed";
pub const LIMITED_TYPE_STRING_DRAFT_PICK_TWO: &str = "PickTwoDraft";
pub const LIMITED_TYPE_STRING_DRAFT_PICK_TWO_TRAD: &str = "PickTwoTradDraft";
pub const LIMITED_TYPE_STRING_DRAFT_PICK_TWO_QUICK: &str = "PickTwoQuickDraft";
pub const LIMITED_TYPE_STRING_DRAFT_CONTENDER: &str = "ContenderDraft";
pub const LIMITED_TYPE_LIST: &[&str] = &[
    "PremierDraft",
    "QuickDraft",
    "TradDraft",
    "Sealed",
    "TradSealed",
    "PickTwoDraft",
    "PickTwoTradDraft",
    "ContenderDraft",
];
pub const LIMITED_USER_GROUP_ALL: &str = "All";
pub const LIMITED_USER_GROUP_BOTTOM: &str = "Bottom";
pub const LIMITED_USER_GROUP_MIDDLE: &str = "Middle";
pub const LIMITED_USER_GROUP_TOP: &str = "Top";
pub const LIMITED_GROUPS_LIST: &[&str] = &["All", "Top", "Middle", "Bottom"];
/// 17Lands replaced custom start_date/end_date ranges with these preset
/// "time_period" values (the drop-down on the card pages). Maps the UI label to
/// the query value the endpoint expects; confirm against the browser Network tab
/// if a preset ever stops returning data.
pub const TIME_PERIOD_OPTIONS: &[(&str, &str)] = &[
    ("All Time", "ALL_TIME"),
    ("Latest Event", "LATEST_EVENT"),
    ("Last Two Weeks", "LAST_TWO_WEEKS"),
    ("Last Week", "LAST_WEEK"),
    ("Last Day", "LAST_DAY"),
    ("First Week", "FIRST_WEEK"),
    ("All Except First Week", "ALL_EXCEPT_FIRST_WEEK"),
];
pub const TIME_PERIOD_LABELS: &[&str] = &[
    "All Time",
    "Latest Event",
    "Last Two Weeks",
    "Last Week",
    "Last Day",
    "First Week",
    "All Except First Week",
];
pub const TIME_PERIOD_DEFAULT_LABEL: &str = "All Time";
pub const TIME_PERIOD_DEFAULT: &str = "ALL_TIME";
pub const SET_TYPE_EXPANSION: &str = "expansion";
pub const SET_TYPE_ALCHEMY: &str = "alchemy";
pub const SET_TYPE_MASTERS: &str = "masters";
pub const SET_TYPE_MASTERPIECE: &str = "masterpiece";
pub const SET_TYPE_CORE: &str = "core";
pub const SET_TYPE_DRAFT_INNOVATION: &str = "draft_innovation";
pub const SET_LIST_ARENA: &str = "arena";
pub const SET_LIST_SCRYFALL: &str = "scryfall";
pub const SET_LIST_17LANDS: &str = "17Lands";
pub const SET_LIST_FIELDS: &[&str] = &["arena", "scryfall", "17Lands"];
pub const SET_START_DATE: &str = "start_date";
pub const SET_SELECTION_ALL: &str = "ALL";
pub const SET_SELECTION_CUBE: &str = "CUBE";
pub const SET_RELEASE_OFFSET_DAYS: i32 = -7;
pub const SET_LIST_COUNT_MAX: i32 = 50;
pub const SET_ARENA_CUBE_START_OFFSET_DAYS: i32 = -25;
pub const SUPPORTED_SET_TYPES: &[&str] = &[
    "expansion",
    "alchemy",
    "masters",
    "core",
    "draft_innovation",
];
pub const LETTER_GRADE_A_PLUS: &str = "A+";
pub const LETTER_GRADE_A: &str = "A ";
pub const LETTER_GRADE_A_MINUS: &str = "A-";
pub const LETTER_GRADE_B_PLUS: &str = "B+";
pub const LETTER_GRADE_B: &str = "B ";
pub const LETTER_GRADE_B_MINUS: &str = "B-";
pub const LETTER_GRADE_C_PLUS: &str = "C+";
pub const LETTER_GRADE_C: &str = "C ";
pub const LETTER_GRADE_C_MINUS: &str = "C-";
pub const LETTER_GRADE_D_PLUS: &str = "D+";
pub const LETTER_GRADE_D: &str = "D ";
pub const LETTER_GRADE_D_MINUS: &str = "D-";
pub const LETTER_GRADE_F: &str = "F ";
pub const LETTER_GRADE_NA: &str = " ";
pub const LETTER_GRADE_SB: &str = "SB";
pub const CARD_TYPE_CREATURE: &str = "Creature";
pub const CARD_TYPE_PLANESWALKER: &str = "Planeswalker";
pub const CARD_TYPE_INSTANT: &str = "Instant";
pub const CARD_TYPE_SORCERY: &str = "Sorcery";
pub const CARD_TYPE_ENCHANTMENT: &str = "Enchantment";
pub const CARD_TYPE_ARTIFACT: &str = "Artifact";
pub const CARD_TYPE_LAND: &str = "Land";
pub const CARD_TYPE_SELECTION_ALL: &str = "All Cards";
pub const CARD_TYPE_SELECTION_CREATURES: &str = "Creatures";
pub const CARD_TYPE_SELECTION_NONCREATURES: &str = "Noncreatures";
pub const CARD_TYPE_SELECTION_NON_LANDS: &str = "Non-Lands";
pub const TABLE_MISSING: &str = "missing";
pub const TABLE_PACK: &str = "pack";
pub const TABLE_COMPARE: &str = "compare";
pub const TABLE_TAKEN: &str = "taken";
pub const TABLE_SUGGEST: &str = "suggest";
pub const TABLE_STATS: &str = "stats";
pub const TABLE_SETS: &str = "sets";
pub const CARD_RARITY_COMMON: &str = "common";
pub const CARD_RARITY_UNCOMMON: &str = "uncommon";
pub const CARD_RARITY_RARE: &str = "rare";
pub const CARD_RARITY_MYTHIC: &str = "mythic";
/// Dictionaries
/// Used to identify the limited type based on log string
pub const LIMITED_TYPES_DICT: &[(&str, i32)] = &[
    ("PremierDraft", 2),
    ("QuickDraft", 3),
    ("TradDraft", 4),
    ("BotDraft", 3),
    ("Sealed", 5),
    ("TradSealed", 6),
    ("PickTwoDraft", 7),
    ("PickTwoTradDraft", 8),
    ("PickTwoQuickDraft", 9),
    ("ContenderDraft", 10),
];
pub const COLOR_NAMES_DICT: &[(&str, &str)] = &[
    ("W", "White"),
    ("U", "Blue"),
    ("B", "Black"),
    ("R", "Red"),
    ("G", "Green"),
    ("WU", "Azorius"),
    ("UB", "Dimir"),
    ("BR", "Rakdos"),
    ("RG", "Gruul"),
    ("WG", "Selesnya"),
    ("WB", "Orzhov"),
    ("BG", "Golgari"),
    ("UG", "Simic"),
    ("UR", "Izzet"),
    ("WR", "Boros"),
    ("WUR", "Jeskai"),
    ("UBG", "Sultai"),
    ("WBR", "Mardu"),
    ("URG", "Temur"),
    ("WBG", "Abzan"),
    ("WUB", "Esper"),
    ("UBR", "Grixis"),
    ("BRG", "Jund"),
    ("WRG", "Naya"),
    ("WUG", "Bant"),
    ("WUBR", "Not-Green"),
    ("UBRG", "Not-White"),
    ("WBRG", "Not-Blue"),
    ("WURG", "Not-Black"),
    ("WUBG", "Not-Red"),
    ("WUBRG", "Five-Color"),
];
pub const DECK_COLORS: &[&str] = &[
    "All Decks",
    "W",
    "U",
    "B",
    "R",
    "G",
    "WU",
    "UB",
    "BR",
    "RG",
    "WG",
    "WB",
    "BG",
    "UG",
    "UR",
    "WR",
    "WUR",
    "UBG",
    "WBR",
    "URG",
    "WBG",
    "WUB",
    "UBR",
    "BRG",
    "WRG",
    "WUG",
    "WUBR",
    "UBRG",
    "WBRG",
    "WURG",
    "WUBG",
    "WUBRG",
];
pub const DECK_FILTERS: &[&str] = &[
    "Auto",
    "All Decks",
    "W",
    "U",
    "B",
    "R",
    "G",
    "WU",
    "UB",
    "BR",
    "RG",
    "WG",
    "WB",
    "BG",
    "UG",
    "UR",
    "WR",
    "WUR",
    "UBG",
    "WBR",
    "URG",
    "WBG",
    "WUB",
    "UBR",
    "BRG",
    "WRG",
    "WUG",
    "WUBR",
    "UBRG",
    "WBRG",
    "WURG",
    "WUBG",
    "WUBRG",
];
pub const CARD_COLORS_DICT: &[(&str, &str)] = &[
    ("White", "W"),
    ("Black", "B"),
    ("Blue", "U"),
    ("Red", "R"),
    ("Green", "G"),
    ("NC", ""),
];
pub const WIN_RATE_FIELDS_DICT: &[(&str, &str)] = &[
    ("gihwr", "gih"),
    ("ohwr", "ngoh"),
    ("gpwr", "ngp"),
    ("gnswr", "ngnd"),
    ("gdwr", "ngd"),
];
pub const COLUMNS_OPTIONS_MAIN_DICT: &[(&str, &str)] = &[
    ("ATA: Average Taken At", "ata"),
    ("ALSA: Average Last Seen At", "alsa"),
    ("IWD: Improvement When Drawn", "iwd"),
    ("OHWR: Opening Hand Win Rate", "ohwr"),
    ("GPWR: Games Played Win Rate", "gpwr"),
    ("GIHWR: Games In Hand Win Rate", "gihwr"),
    ("GDWR: Games Drawn Win Rate", "gdwr"),
    ("GNSWR: Games Not Seen Win Rate", "gnswr"),
    ("WHEEL: Probability of Wheeling", "wheel"),
    ("COLORS: Card Colors", "colors"),
];
pub const COLUMNS_OPTIONS_EXTRA_DICT: &[(&str, &str)] = &[
    ("DISABLED: Remove Column", "disabled"),
    ("ATA: Average Taken At", "ata"),
    ("ALSA: Average Last Seen At", "alsa"),
    ("IWD: Improvement When Drawn", "iwd"),
    ("OHWR: Opening Hand Win Rate", "ohwr"),
    ("GPWR: Games Played Win Rate", "gpwr"),
    ("GIHWR: Games In Hand Win Rate", "gihwr"),
    ("GDWR: Games Drawn Win Rate", "gdwr"),
    ("GNSWR: Games Not Seen Win Rate", "gnswr"),
    ("WHEEL: Probability of Wheeling", "wheel"),
    ("COLORS: Card Colors", "colors"),
];
pub const GRADE_ORDER_DICT: &[(&str, i32)] = &[
    ("A+", 14),
    ("A ", 13),
    ("A-", 12),
    ("B+", 11),
    ("B ", 10),
    ("B-", 9),
    ("C+", 8),
    ("C ", 7),
    ("C-", 6),
    ("D+", 5),
    ("D ", 4),
    ("D-", 3),
    ("F ", 2),
    ("SB", 1),
    (" ", 0),
];
pub const TIER_CONVERSION_RATINGS_GRADES_DICT: &[(&str, f64)] = &[
    ("A+", 5.0),
    ("A ", 4.6),
    ("A-", 4.2),
    ("B+", 3.8),
    ("B ", 3.5),
    ("B-", 3.1),
    ("C+", 2.7),
    ("C ", 2.3),
    ("C-", 1.9),
    ("D+", 1.5),
    ("D ", 1.2),
    ("D-", 0.8),
    ("F ", 0.4),
];
pub const GRADE_DEVIATION_DICT: &[(&str, f64)] = &[
    ("A+", 2.0),
    ("A ", 1.67),
    ("A-", 1.33),
    ("B+", 1.0),
    ("B ", 0.67),
    ("B-", 0.33),
    ("C+", 0.0),
    ("C ", -0.33),
    ("C-", -0.67),
    ("D+", -1.0),
    ("D ", -1.33),
    ("D-", -1.67),
];
pub const CARD_RARITY_DICT: &[(i32, &str)] = &[
    (1, "common"),
    (2, "common"),
    (3, "uncommon"),
    (4, "rare"),
    (5, "mythic"),
];
pub const UI_SIZE_DICT: &[(&str, f64)] = &[
    ("40%", 0.4),
    ("50%", 0.5),
    ("60%", 0.6),
    ("70%", 0.7),
    ("80%", 0.8),
    ("90%", 0.9),
    ("100%", 1.0),
    ("110%", 1.1),
    ("120%", 1.2),
    ("130%", 1.3),
    ("140%", 1.4),
    ("150%", 1.5),
    ("160%", 1.6),
    ("170%", 1.7),
    ("180%", 1.8),
    ("190%", 1.9),
    ("200%", 2.0),
    ("210%", 2.1),
    ("220%", 2.2),
    ("230%", 2.3),
    ("240%", 2.4),
    ("250%", 2.5),
];
pub const PICK_TWO_EVENT_STRING: &str = "PickTwo";
pub const CARD_RATINGS_BACKOFF_DELAY_SECONDS: i32 = 30;
pub const CARD_RATINGS_INTER_DELAY_SECONDS: i32 = 1;
pub const CARD_RATINGS_ATTEMPT_MAX: i32 = 5;
/// --- MANA FIXING HEURISTICS ---
/// Substrings to search for in card oracle text (Case Insensitive)
pub const FIXING_KEYWORDS: &[&str] = &[
    "mana of any color",
    "mana of any one color",
    "mana of any type",
    "mana of the chosen color",
    "choose a color",
    "search your library for a land card",
    "search your library for a basic land",
    "search your library for a land",
    "search your library for a plains",
    "search your library for an island",
    "search your library for a swamp",
    "search your library for a mountain",
    "search your library for a forest",
    "search your library for up to two basic land cards",
    "search your library for up to X basic land cards",
    "basic landcycling",
    "plainscycling",
    "islandcycling",
    "swampcycling",
    "mountaincycling",
    "forestcycling",
    "create a treasure",
    "create x treasure",
    "create a gold token",
    "whenever enchanted land is tapped for mana, its controller adds an additional one mana of any color",
];
/// Cards with these strings in their NAME are likely fixers.
pub const FIXING_NAMES: &[&str] = &[
    "riveteers overlook",
    "brokers hideout",
    "cabaretti courtyard",
    "maestros theater",
    "obscura storefront",
    "great hall",
    "cactus preserve",
    "guild globe",
    "omenpath journey",
];
pub const DATA_FIELD_TAGS: &str = "tags";
/// Map internal Scryfall tags to UI-friendly icons and labels
pub const TAG_VISUALS: &[(&str, &str)] = &[
    ("removal", "🎯 Removal"),
    ("evasion", "🦅 Evasion"),
    ("card_advantage", "📚 Advantage"),
    ("fixing_ramp", "🌈 Fixing"),
    ("fixing", "🌈 Fixing"),
    ("combat_trick", "⚔️ Trick"),
    ("enhancement", "🛡️ Enhance"),
    ("token_maker", "👯 Tokens"),
    ("lifegain", "💖 Lifegain"),
    ("mana_sink", "⚙️ Sink"),
    ("protection", "🛡️ Protect"),
    ("hate", "🚫 Hate"),
];
/// Known corrupted mappings returned by 17Lands API
pub const CARD_NAME_CORRECTIONS: &[(&str, &str)] = &[
    ("Bespoke B?", "Bespoke Bō"),
    ("Bespoke B", "Bespoke Bō"),
    ("Bespoke BÃ´", "Bespoke Bō"),
];
/// --- Remote ETL Pipeline ---
pub const REMOTE_MANIFEST_URL: &str =
    "https://unrealities.github.io/MTGA_Draft_17Lands/manifest.json";
pub const REMOTE_DATASET_BASE_URL: &str = "https://unrealities.github.io/MTGA_Draft_17Lands/";

/// `DATA_FIELD_17LANDS_DICT` without its last entry (`DATA_SECTION_IMAGES`),
/// which maps to a list in Python. See [`DATA_FIELD_17LANDS_IMAGE_FIELDS`].
pub const DATA_FIELD_17LANDS_DICT: &[(&str, &str)] = &[
    (DATA_FIELD_GIHWR, DATA_FIELD_17LANDS_GIHWR),
    (DATA_FIELD_OHWR, DATA_FIELD_17LANDS_OHWR),
    (DATA_FIELD_GPWR, DATA_FIELD_17LANDS_GPWR),
    (DATA_FIELD_ALSA, DATA_FIELD_17LANDS_ALSA),
    (DATA_FIELD_IWD, DATA_FIELD_17LANDS_IWD),
    (DATA_FIELD_ATA, DATA_FIELD_17LANDS_ATA),
    (DATA_FIELD_NGP, DATA_FIELD_17LANDS_NGP),
    (DATA_FIELD_NGOH, DATA_FIELD_17LANDS_NGOH),
    (DATA_FIELD_GIH, DATA_FIELD_17LANDS_GIH),
    (DATA_FIELD_GNSWR, DATA_FIELD_17LANDS_GNSWR),
    (DATA_FIELD_NGND, DATA_FIELD_17LANDS_NGND),
    (DATA_FIELD_GDWR, DATA_FIELD_17LANDS_GDWR),
    (DATA_FIELD_NGD, DATA_FIELD_17LANDS_NGD),
];

/// Python: `DATA_FIELD_17LANDS_DICT[DATA_SECTION_IMAGES]`.
pub const DATA_FIELD_17LANDS_IMAGE_FIELDS: &[&str] =
    &[DATA_FIELD_17LANDS_IMAGE, DATA_FIELD_17LANDS_IMAGE_BACK];

/// One `CARD_TYPE_DICT` value: `(card types, flag, flag, flag)`. The Python code
/// never names the three booleans; keep the positions.
pub type CardTypeSelection = (&'static [&'static str], bool, bool, bool);

const ALL_CARD_TYPES: &[&str] = &[
    CARD_TYPE_CREATURE,
    CARD_TYPE_PLANESWALKER,
    CARD_TYPE_INSTANT,
    CARD_TYPE_SORCERY,
    CARD_TYPE_ENCHANTMENT,
    CARD_TYPE_ARTIFACT,
    CARD_TYPE_LAND,
];
const NON_LAND_CARD_TYPES: &[&str] = &[
    CARD_TYPE_CREATURE,
    CARD_TYPE_PLANESWALKER,
    CARD_TYPE_INSTANT,
    CARD_TYPE_SORCERY,
    CARD_TYPE_ENCHANTMENT,
    CARD_TYPE_ARTIFACT,
];

pub const CARD_TYPE_DICT: &[(&str, CardTypeSelection)] = &[
    (CARD_TYPE_SELECTION_ALL, (ALL_CARD_TYPES, true, false, true)),
    (
        CARD_TYPE_SELECTION_CREATURES,
        (&[CARD_TYPE_CREATURE], true, false, true),
    ),
    (
        CARD_TYPE_SELECTION_NONCREATURES,
        (&[CARD_TYPE_CREATURE], false, false, true),
    ),
    (
        CARD_TYPE_SELECTION_NON_LANDS,
        (NON_LAND_CARD_TYPES, true, false, true),
    ),
];

/// Wheel-chance polynomial coefficients, one row per pack-pick distance (see
/// the Python source for the derivation notes); evaluated with `numpy.polyval`,
/// highest power first.
pub const WHEEL_COEFFICIENTS: [[f64; 4]; 6] = [
    [-0.46, 7.97, -27.43, 26.61],
    [-0.33, 6.31, -23.12, 23.86],
    [-0.19, 4.39, -17.06, 17.71],
    [-0.06, 2.27, -9.22, 9.43],
    [0.08, 0.15, -1.88, 2.36],
    [0.25, -2.65, 9.76, -11.21],
];

/// Look a key up in one of the ordered-pair tables above (Python `dict.get`).
pub fn lookup<K: Borrow<Q>, Q: PartialEq + ?Sized, V: Copy>(
    table: &[(K, V)],
    key: &Q,
) -> Option<V> {
    table
        .iter()
        .find(|(k, _)| k.borrow() == key)
        .map(|(_, v)| *v)
}

/// Find the first key whose value equals `value` (inverse of [`lookup`]).
pub fn reverse_lookup<K: Copy, V: Borrow<Q>, Q: PartialEq + ?Sized>(
    table: &[(K, V)],
    value: &Q,
) -> Option<K> {
    table
        .iter()
        .find(|(_, v)| v.borrow() == value)
        .map(|(k, _)| *k)
}

/// UI label -> 17Lands query value, falling back to All Time.
pub fn time_period_value(label: &str) -> &'static str {
    lookup(TIME_PERIOD_OPTIONS, label).unwrap_or(TIME_PERIOD_DEFAULT)
}

/// 17Lands query value -> UI label, falling back to All Time.
pub fn time_period_label(value: &str) -> &'static str {
    TIME_PERIOD_OPTIONS
        .iter()
        .find(|(_, v)| *v == value)
        .map_or(TIME_PERIOD_DEFAULT_LABEL, |(label, _)| label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_period_round_trip() {
        assert_eq!(time_period_value("Last Week"), "LAST_WEEK");
        assert_eq!(time_period_value("nonsense"), "ALL_TIME");
        assert_eq!(time_period_label("LAST_WEEK"), "Last Week");
        assert_eq!(time_period_label("nonsense"), "All Time");
        for label in TIME_PERIOD_LABELS {
            assert_eq!(time_period_label(time_period_value(label)), *label);
        }
    }

    #[test]
    fn limited_type_dict_maps_strings() {
        assert_eq!(
            lookup(LIMITED_TYPES_DICT, LIMITED_TYPE_STRING_DRAFT_PREMIER),
            Some(LIMITED_TYPE_DRAFT_PREMIER_V2)
        );
        assert_eq!(
            lookup(LIMITED_TYPES_DICT, LIMITED_TYPE_STRING_DRAFT_BOT),
            Some(LIMITED_TYPE_DRAFT_QUICK)
        );
    }

    #[test]
    fn derived_lists_match_python() {
        assert_eq!(DECK_COLORS.len(), 1 + COLOR_NAMES_DICT.len());
        assert_eq!(DECK_COLORS[0], FILTER_OPTION_ALL_DECKS);
        assert_eq!(DECK_FILTERS[0], FILTER_OPTION_AUTO);
        assert_eq!(DECK_FILTERS.len(), DECK_COLORS.len() + 1);
        assert_eq!(COLOR_NAMES_DICT.len(), 5 + 10 + 10 + 5 + 1);
        assert_eq!(LABEL_TO_COLUMN_FIELD.len(), COLUMN_FIELD_LABELS.len());
        assert_eq!(
            reverse_lookup(COLUMN_FIELD_LABELS, "wheel"),
            None,
            "reverse_lookup searches values, not keys"
        );
        assert_eq!(
            reverse_lookup(LABEL_TO_COLUMN_FIELD, "gihwr"),
            Some("GIH WR: Games in Hand Win Rate")
        );
    }

    #[test]
    fn card_color_tables() {
        assert_eq!(CARD_COLORS, ["W", "U", "B", "R", "G"]);
        assert_eq!(lookup(CARD_COLORS_DICT, CARD_COLOR_LABEL_NC), Some(""));
        assert_eq!(lookup(COLOR_NAMES_DICT, "WUBRG"), Some("Five-Color"));
        assert_eq!(lookup(CARD_RARITY_DICT, &2), Some(CARD_RARITY_COMMON));
    }

    #[test]
    fn grade_tables() {
        assert_eq!(lookup(GRADE_ORDER_DICT, LETTER_GRADE_A_PLUS), Some(14));
        assert_eq!(lookup(GRADE_ORDER_DICT, LETTER_GRADE_NA), Some(0));
        assert_eq!(
            lookup(TIER_CONVERSION_RATINGS_GRADES_DICT, LETTER_GRADE_F),
            Some(0.4)
        );
        assert_eq!(lookup(GRADE_DEVIATION_DICT, LETTER_GRADE_B_PLUS), Some(1.0));
    }

    #[test]
    fn card_type_dict_and_wheel() {
        let (types, a, b, c) = lookup(CARD_TYPE_DICT, CARD_TYPE_SELECTION_NON_LANDS).unwrap();
        assert_eq!(types.len(), 6);
        assert!(!types.contains(&CARD_TYPE_LAND));
        assert_eq!((a, b, c), (true, false, true));
        assert_eq!(WHEEL_COEFFICIENTS[5][3], -11.21);
        assert_eq!(DATA_FIELD_17LANDS_DICT.len(), 13);
    }

    #[test]
    fn sql_queries_reference_tables() {
        assert!(LOCAL_DATABASE_ENUMERATOR_QUERY.contains("'SubType'"));
        assert_eq!(LOCAL_DATABASE_CARDS_QUERY, "SELECT * FROM Cards");
    }
}
