import statistics as stats
from typing import Tuple
from pydantic import BaseModel
from src.dataset import Dataset
from src.constants import (
    DECK_COLORS,
    DATA_FIELD_NAME,
    DATA_FIELD_DECK_COLORS,
    WIN_RATE_OPTIONS,
    DATA_FIELD_GIHWR,
    DATA_FIELD_GIHWR_ESTIMATE,
    FILTER_OPTION_ALL_DECKS,
)


class ColorMetrics(BaseModel):
    mean: float = 0.0
    std: float = 0.0
    count: int = 0  # distinct cards with a non-zero value for this color/field


class SetMetrics:
    """
    This class is used to calculate the mean, standard deviation for a MTG set dataset.
    """

    def __init__(self, dataset: Dataset, digits: int = 2):
        self._color_metrics: dict = {}
        self._digits: int = digits
        self.generate_metrics(dataset)

    def get_metrics(self, color: str, field: str) -> Tuple[float, float]:
        """
        Get the mean and standard deviation metrics for a specific color and field.
        """
        mean, std = (0.0, 0.0)

        if field in self._color_metrics and color in self._color_metrics[field]:
            mean = self._color_metrics[field][color].mean
            std = self._color_metrics[field][color].std

        return round(mean, self._digits), round(std, self._digits)

    def get_sample_count(self, color: str, field: str) -> int:
        """Number of distinct cards that contributed to get_metrics(color, field)."""
        if field in self._color_metrics and color in self._color_metrics[field]:
            return self._color_metrics[field][color].count
        return 0

    def calculate_percentile(self, winrate: float, colors: str, field: str) -> float:
        """
        Calculate the percentile for a given win rate, color, and field using the cumulative distribution function (CDF) of a normal distribution.
        """
        mean, std = self.get_metrics(colors, field)

        percentile = round(stats.NormalDist(mu=mean, sigma=std).cdf(winrate) * 100, 2)

        return percentile

    def generate_metrics(self, dataset: Dataset) -> None:
        """
        Calculate the mean and standard deviation for all of the supported colors and win rate fields
        """
        if not dataset:
            return

        # Iterate over the supported colors and generate the metrics for each color
        for field in WIN_RATE_OPTIONS:
            self._color_metrics[field] = {}
            for color in DECK_COLORS:
                self._color_metrics[field][color] = self.generate_color_metrics(
                    color, field, dataset
                )
        # For the advisor and the deck builder: the GIH WR of every card they
        # can score, estimates included (card_utils.overall_win_rate). The
        # figures shown to users stay those of the cards 17Lands rates.
        self._color_metrics[DATA_FIELD_GIHWR_ESTIMATE] = {
            FILTER_OPTION_ALL_DECKS: self.generate_color_metrics(
                FILTER_OPTION_ALL_DECKS, DATA_FIELD_GIHWR_ESTIMATE, dataset
            )
        }

    def generate_color_metrics(
        self, color: str, field: str, dataset: Dataset
    ) -> ColorMetrics:
        """
        Calculate the mean and standard deviation for a specific color and field
        """
        metrics = ColorMetrics()

        processed_cards = set()
        unique_gihwr = []

        # Use a localized variable to avoid masking the dataset argument
        dataset_dict = dataset.get_card_ratings()

        if not dataset_dict:
            return metrics

        from src.utils import normalize_color_string

        std_color = normalize_color_string(color)

        # Iterate over the card list and retrieve the GIHWR for unique cards
        for card_data in dataset_dict.values():
            card_name = card_data.get(DATA_FIELD_NAME)
            if not card_name:
                continue

            # O(1) hash lookup prevents fatal hangs when processing massive Day 1 datasets
            if card_name not in processed_cards:
                processed_cards.add(card_name)

                deck_stats = card_data.get(DATA_FIELD_DECK_COLORS, {})
                if std_color not in deck_stats:
                    continue

                color_stats = deck_stats[std_color]
                if field == DATA_FIELD_GIHWR_ESTIMATE:
                    val = color_stats.get(DATA_FIELD_GIHWR) or color_stats.get(field, 0.0)
                elif field not in color_stats:
                    continue
                else:
                    val = color_stats[field]
                # Only include valid data points to avoid calculating empty metrics
                if val != 0.0:
                    unique_gihwr.append(round(val, self._digits))

        if not unique_gihwr:
            return metrics

        metrics.count = len(unique_gihwr)
        metrics.mean = stats.mean(unique_gihwr)
        metrics.std = stats.pstdev(unique_gihwr)

        return metrics
