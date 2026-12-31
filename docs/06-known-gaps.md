# Scoring: Known Gaps and Open Questions

**As of:** 2026-12-30 | **Engine version:** 6.0

What the scoring engine can't see yet, what to test next, and what was tested and left out. How it scores today is in [Business Logic & Scoring](03-business-logic.md). When a test settles something here, update this page.

Results are points of game win rate, with the standard error in brackets. Most tests use two measures, and a change should pass both:

- **Draw luck:** what drawing the deck's cards did to the odds of winning. Which cards you draw is luck, so a good player can't make a card look better than it is.
- **Deck model:** a model of which finished decks win, fitted on real results. It knows the cards, colors and player, but drafters chose their decks, so it isn't an experiment.

**Registered** means the question and the pass mark were written down before the test. **Exploratory** means we looked at the data first, so treat it as a lead.

## 1. Known gaps

| Gap | What we know | Status |
|---|---|---|
| **Three-color decks** | The engine almost always drafts two colors. Fit to the pair adds about nothing in KTK, SNC and TDM. Players of equal skill win more with two colors there, but a version of the advisor kept to three colors did about as well or better in KTK and SNC: +0.5 and −0.1 on one deck model, +1.3 and +1.35 on another. It gained nothing in TDM. | Exploratory |
| **GIH WR misjudges kinds of cards** | Blue looks better than it plays, because better players draft it. Red cards, gold cards and rares look worse. Correcting by color and rarity at half strength passed twice, last at +0.20 (0.05) on draw luck and +0.31 (0.05) on the deck model. At full strength it failed on draw luck twice (#345). It isn't in the app yet. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-version/experiments/2026-12-31-combined-version/RESULTS.md) | Registered, half strength passed |
| **Which pair wins** | The engine follows the colors of your best cards, not which pairs win. At equal card quality, the pairs it ends in do about 1.0 point (0.1) worse than the ones players end in, in all 19 sets. Adding a pair's strength to the deck score isn't the fix: it drafts much worse decks (section 3). | Exploratory |
| **Creatures and removal** | Not counted. A deck score that counts them drafted decks worth +0.446 and +0.295 on real results. Both had to reach 0.30, and sets disagreed widely. [Results](../experiments/2026-12-23-headroom-results/RESULTS.md) | Registered, not settled |
| **Synergy** | Not counted. Pairs of cards predicted wins slightly beyond the single cards, but under the pass mark. [Summary](../experiments/2026-12-23-headroom.md) | Registered, stopped |
| **Number of lands** | Neither score can compare 16 lands with 17. The difference in real games was too small to settle, so Suggest Deck offers both. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/deck-rules/experiments/2026-12-25-land-swap/RESULTS.md) | Not settled |
| **Lands in decks of three or more colors** | The deck score only counts missing fixing. It can't tell a good land from an ordinary one. | Not tested in general |
| **Other formats** | The weights and tests come from best-of-one Premier Draft with eight players. Traditional Draft, Pick-Two and Sealed use the same weights untested. | Not tested |

## 2. Open questions

1. **Should the advisor draft three colors in some sets?** This is the largest lead. It needs a registered test in KTK, SNC and TDM.
2. **Does the half-strength color and rarity correction hold in new sets?** Every test so far is graded on the same games from 19 sets.

Settled on 2026-12-31: the half-strength correction helps, and the drafter's colors don't need recent picks to count more, nor a card's score a bonus for standing out in its pack. The three changes together gained +0.18 (0.06) on draw luck and +0.36 (0.05) on the deck model, and the two removals cost nothing measurable. Each has its own pull request. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-version/experiments/2026-12-31-combined-version/RESULTS.md)

Settled on 2026-12-30, in [an earlier test](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/open-questions/experiments/2026-12-30-open-questions/RESULTS.md): the base score still needs the pair's win rate (about +0.08), and fit and strong lands add up in full.

## 3. Tested and left out

Don't retry these without new evidence.

| Idea | Result |
|---|---|
| Marking down off-color cards in Pack 1 | No gain on any measure: −0.04 (0.04) on the deck model and −0.23 (0.04) on draw luck. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md) |
| Counting the color pair's own strength in the deck score | −1.40 (0.28) on draw luck and −1.27 (0.22) on the deck model when strong pairs are favored; worse still when they are marked down. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/open-questions/experiments/2026-12-30-open-questions/RESULTS.md) |
| Improvement when drawn and opening-hand win rate in the rating | On top of the color and rarity correction: −0.23 (0.18) on draw luck, +0.22 (0.13) on the deck model. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Counting three-color decks in fit | +0.09 (0.04) and +0.05 (0.05); not clearly better on both, even in KTK, SNC and TDM. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Fitting the deck score to each set | Not settled, and no sign that it works. [Results](../experiments/2026-12-28-set-facts/RESULTS.md) |
| Reading signals about open colors | Pack 1 predicts 2% to 7% of how colors flow later, worth about 0.05 points. Exploratory. |
| Rating empty deck slots below an average card | Drafts worse decks. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/replacement-level/experiments/2026-12-25-replacement-level/RESULTS.md) |

## 4. How much is left

An advisor that knew every pack in advance, and built the deck our models like best, gained +2.7 points on the deck models and +0.9 (0.4) on draw luck. That is a ceiling, because nobody can see future packs. Our guess is that about 1 point at most can still be reached. This was exploratory, and the models are least reliable for decks unlike the ones people play.
