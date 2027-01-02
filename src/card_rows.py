"""
src/card_rows.py
One card as a row of a card table: the text of each cell and the row's color tag.

CardRows is the one place that knows how a column is shown: win rates in the
player's result format, tier lists, tags, types and counts. A view says which
colors it looks at and adds the cells only it knows, such as the advisor's score.
"""

from typing import NamedTuple

from src import constants

# When a card's numbers come from All Decks instead of the view's colors.
IF_ABSENT = "absent"  # the dataset has no entry for the card in these colors
IF_UNRATED = "unrated"  # it has no GIH win rate in these colors

EMPTY = "-"
NOT_IN_TIER_LIST = "NA"

_TYPES = (
    "Creature",
    "Enchantment",
    "Land",
    "Artifact",
    "Planeswalker",
    "Instant",
    "Sorcery",
    "Battle",
)
_COLOR_TAGS = {
    constants.CARD_COLOR_SYMBOL_WHITE: constants.CARD_ROW_COLOR_WHITE_TAG,
    constants.CARD_COLOR_SYMBOL_BLUE: constants.CARD_ROW_COLOR_BLUE_TAG,
    constants.CARD_COLOR_SYMBOL_BLACK: constants.CARD_ROW_COLOR_BLACK_TAG,
    constants.CARD_COLOR_SYMBOL_RED: constants.CARD_ROW_COLOR_RED_TAG,
    constants.CARD_COLOR_SYMBOL_GREEN: constants.CARD_ROW_COLOR_GREEN_TAG,
}


class CardRow(NamedTuple):
    values: list
    tag: str


class CardRows:
    """Turns cards into the rows of one table.

    color is the deck color whose 17Lands numbers the table shows. fallback
    (IF_ABSENT or IF_UNRATED) says when a card shows its All Decks numbers
    instead. counted is False where a card stands for itself, not for the copies
    a player has. percent_sign writes win rates as "58.3%"."""

    def __init__(
        self,
        settings,
        metrics,
        color=constants.FILTER_OPTION_ALL_DECKS,
        tier_data=None,
        *,
        fallback=None,
        counted=True,
        percent_sign=False,
    ):
        self._settings = settings
        self._metrics = metrics
        self._color = color
        self._tier_data = tier_data or {}
        self._fallback = fallback
        self._counted = counted
        self._percent_sign = percent_sign

    def row(self, card, fields, index, own=None) -> CardRow:
        """The card's row at position index of the table.

        own holds the cells the view fills itself, by field."""
        own = own or {}
        color, stats = self._stats(card)
        values = [
            own[field] if field in own else self._cell(card, field, color, stats)
            for field in fields
        ]
        return CardRow(values, self._tag(card, index))

    def _stats(self, card):
        """The card's numbers, and the color to grade them against."""
        by_color = card.get(constants.DATA_FIELD_DECK_COLORS, {})
        all_decks = by_color.get(constants.FILTER_OPTION_ALL_DECKS, {})
        stats = by_color.get(self._color, {})
        if self._fallback == IF_UNRATED and not stats.get(constants.DATA_FIELD_GIHWR):
            return constants.FILTER_OPTION_ALL_DECKS, all_decks
        if self._fallback == IF_ABSENT and self._color not in by_color:
            # Graded against the chosen colors all the same, as Custom Deck always did.
            return self._color, all_decks
        return self._color, stats

    def _cell(self, card, field, color, stats):
        if field == "name":
            return card.get("name", "Unknown")
        if field == "count":
            return str(card.get("count", 1)) if self._counted else EMPTY
        if field == "cmc":
            return str(card.get("cmc", 0))
        if field == "types":
            return _types(card.get("types", []))
        if field == "mana_cost":
            return card.get("mana_cost", "")
        if field == "colors":
            return "".join(card.get("colors", []))
        if field == "tags":
            return _tag_icons(card.get("tags", []))
        if constants.FILTER_OPTION_TIER in field:
            return self._tier(card, field)
        return self._number(stats.get(field, 0.0), color, field)

    def _tier(self, card, field):
        tier_list = self._tier_data.get(field)
        rating = tier_list.ratings.get(card.get("name", "")) if tier_list else None
        return rating.rating if rating else NOT_IN_TIER_LIST

    def _number(self, value, color, field):
        if not value or value == EMPTY:
            return EMPTY
        is_win_rate = field in constants.WIN_RATE_OPTIONS
        graded = self._graded(value, color, field) if is_win_rate else None
        if graded is not None:
            return graded
        text = f"{value:.1f}" if isinstance(value, float) else str(value)
        return f"{text}%" if is_win_rate and self._percent_sign else text

    def _graded(self, value, color, field):
        """The win rate as a grade or a 0-5 rating, compared with the set's other
        cards. None to show the win rate itself."""
        result_format = self._settings.result_format
        if result_format == constants.RESULT_FORMAT_WIN_RATE or not self._metrics:
            return None
        mean, std = self._metrics.get_metrics(color, field)
        if std == 0:
            return None
        if result_format == constants.RESULT_FORMAT_GRADE:
            z_score = (value - mean) / std
            for grade, limit in constants.GRADE_DEVIATION_DICT.items():
                if z_score >= limit:
                    return grade.strip()
            return constants.LETTER_GRADE_F.strip()
        upper, lower = mean + 2.0 * std, mean - 1.67 * std
        rating = (value - lower) / (upper - lower) * 5.0
        return f"{max(0.0, min(5.0, rating)):.1f}"

    def _tag(self, card, index):
        if self._settings.card_colors_enabled:
            return _color_tag(card.get(constants.DATA_FIELD_MANA_COST, ""))
        return "bw_odd" if index % 2 == 0 else "bw_even"


def _types(types):
    """The card types worth showing, 'Creature' always first."""
    shown = [t for t in types or [] if t in _TYPES]
    return " ".join(sorted(shown, key=lambda t: t != "Creature"))


def _tag_icons(tags):
    icons = [constants.TAG_VISUALS.get(t, t).split(" ")[0] for t in tags or []]
    return " ".join(icons) or EMPTY


def _color_tag(mana_cost):
    tags = [tag for color, tag in _COLOR_TAGS.items() if color in (mana_cost or "")]
    if len(tags) > 1:
        return constants.CARD_ROW_COLOR_GOLD_TAG
    return tags[0] if tags else constants.CARD_ROW_COLOR_COLORLESS_TAG
