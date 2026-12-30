# Business Logic & Scoring Specification: "Compositional Brain" (v6.0)

**Engine version:** 6.0 (app 4.41, plus fit to the color pair)

This describes how the app scores today. Rules that were removed, and the tests behind that, are in this file's git history and the release notes.

## 1. What's Left and What It's Worth

There are two scores:

- **Pick score** (the advisor): ranks the cards in a pack. `(base + standout) × castability + value to the deck`
- **Deck score** (Power): ranks whole decks. `75 + 12 × card quality + color cost − 2.5 per missing fixing card − 10 per missing spell`

They meet in **value to the deck**, which is how much a card raises the deck score of the best deck your pool can build.

| What's left | In the pick score | Impact on drafted decks | In the deck score | Impact on a deck |
|---|---|---|---|---|
| **GIH WR** | Base: 15 per standard deviation | Everything below adds to it | Card quality: 12 per standard deviation | ±3.8 |
| **Colors** | Castability: `0.3x` or `0.01x` off color from Pack 2 | +1.4 to +1.7 (with standout) | A price for splashes, extra colors and missing fixing | ±2.1 |
| **Value to the deck** | Weight 1 | +0.5 to +0.65 (before fit and strong lands) | It is the deck score | |
| **Fit to the color pair** | Through value to the deck | about +0.3 | 0.55 per point | ±0.5 |
| **Strong lands** | Through value to the deck | about +0.1 | Not counted | |
| **Win rate in the pair** | In the base, once you have a pair | 0 to +0.1 | Not counted | |
| **Standout** | 10 per standard deviation above the pack | about +0.05 | Not counted | |
| **Missing spells** | Through value to the deck | Not measured alone | −10 each | None in a finished deck |

All impacts are points of game win rate, but the two columns measure different things:

- **Impact on drafted decks:** how much better the advisor's decks are with the part than without it, in simulated drafts of 19 sets. The parts overlap, so don't add them up. Sources: [colors, value to the deck and pair win rate](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md), [fit](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md), [strong lands](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/land-regrade/experiments/2026-12-29-land-regrade/RESULTS.md), [standout](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/standout/experiments/2026-12-29-standout/RESULTS.md).
- **Impact on a deck:** how far the part typically moves one player's deck from another's in the same set (one standard deviation), over about 2.6 million decks in those sets, converted from deck score points.

Neither score looks at the mana curve, the number of creatures or removal spells, or the number of lands.

---

## 2. The Pick Score

### 2.1 Your color pair

Colors are never locked in. Every pick updates each color's weight, and recent picks count more.

- **Weight:** each card in the pool adds `max(0.2, 1 + 2z) × recency` to each of its colors, where `z` is its GIH WR in standard deviations from the set's average. Cards more than one standard deviation below average add nothing.
- **Recency:** from `1.0x` for the first card taken to almost `3.0x` for the latest.
- **Up to 14 cards:** a color is a main color once its weight reaches 2.5.
- **From 15 cards:** the two colors with the most spells are main colors, and so is any color with at least 15% of the color count.
- **Your pair** is the two main colors with the most weight. With fewer than two there is no pair yet.

### 2.2 Base

A card scores 50 at the set's average GIH WR, plus 15 for each standard deviation above it.

- **Win rate in the pair:** once you have a pair, the card's rate there counts `n / (n + 1000)` for `n` games in hand, and its overall rate counts for the rest. At 500 games the pair counts one third, at 9,000 it counts 90%. Without a pair rate, the overall rate is used alone.
- **No win rate yet:** 17Lands hides a card's rate until it has 500 games in hand. Until then the app estimates it from the average pick: the set's average, plus 0.25 standard deviations for each pick the card goes earlier than 4.5, or minus as much for each pick later. Tables still show "-".
- **Reasons shown:** **Better in UB (+6.2)** or **Worse in UB (-5.4)** when the pair moves the score by 5 or more, and **Win rate estimated from average pick**.

### 2.3 Standout

A card more than 0.5 standard deviations above the pack's average GIH WR gains 10 points per standard deviation.

### 2.4 Castability

- **Pack 1:** no penalty.
- **From Pack 2:** a card outside your pair gets `0.3x` ("Off-Color").
- **Double pip:** a card with two or more off-color pips gets `0.01x` ("Uncastable (Double Pip)") and no value to the deck, if the pool has fewer than two fixing cards.

A card without a printed cost counts as one pip. Hybrid mana is checked symbol by symbol; see [hybrid-mana.md](hybrid-mana.md).

### 2.5 Value to the deck

A card's value is V(pool + card) − V(pool), where V is the deck score (section 3) of the pool's best quick build. The quick builds are the ones Suggest Deck ranks (section 4.1).

- **Empty slots:** the pool is padded with 23 stand-ins, colorless 3-mana creatures at the set's average GIH WR. So a card adds value when it beats an average card and fits the deck.
- **Strong lands:** in decks of one or two colors, V adds 0.80 points for each win rate point a nonbasic land adds beyond 0.20. A land's worth comes from how many of the deck's colors it makes and its improvement when drawn (IWD). Ordinary duals, lands that fetch a basic, and lands that make only colors the deck doesn't need add nothing. Colorless utility lands can count. See `src/advisor/land_value.py`.
- **Never negative:** a card can stay in the sideboard, so a value below zero counts as zero.
- **Added to the score:** the values are turned into z-scores over the pack's distinct cards and multiplied by the standard deviation of the pack's scores. Basic lands and double-pip cards are left out. Scores can drop below zero.
- **Reasons shown:** **Better for the deck (+7.4)** or **Worse for the deck** when it moves the score by 5 or more.
- **Speed:** about 0.25 s a pick. A refresh reuses the last result if the pool, pack and ratings are the same.

### 2.6 Shown, not scored

- **Wheel:** the chance a card comes back, from its average last seen pick and its rank in the pack. It is blank for packs under 9 cards, picks 9 and later, Pick-Two and pods that don't have eight players.
- **Open Lanes:** which colors seem to be flowing.
- **Card roles:** tags from Scryfall, such as removal. Once a set has win rates, only the fixing tag affects a score: in the double-pip rule and in the deck score's fixing count.

---

## 3. The Deck Score

It ranks Suggest Deck's builds and drives Auto-Optimize, Sealed Studio and value to the deck. An average two-color deck scores 75, and one point is about 1.3 points of game win rate.

| Part | Deck score | Game win rate |
|---|---|---|
| One card with a GIH WR 4 points higher (about 1 standard deviation) | +0.5 | +0.7 |
| One card with 1 more point of fit | +0.07 | +0.1 |
| Splash | −1.5, and −0.4 per splash card | −1.9, and −0.5 per card |
| Three main colors | −3.3 | −4.2 |
| Four colors, or three and a splash | −5.0 | −6.3 |
| Each missing fixing card, with three or more colors | −2.5 | −3.2 |
| Each missing spell | −10 | −12.6 |

- **Card quality** is the average rating of the deck's spells, in standard deviations from the set's average. A spell's rating is its overall GIH WR, or the estimate for it, plus 0.55 × its fit.
- **Fit** is how much better or worse a spell does in the deck's color pair than overall, less the pair's average of that, times `n / (n + 1000)` for `n` games in the pair. So a strong pair lifts no card. A one-color deck has no fit.
- **Splash cards** are counted by copy, gold cards included.
- **Missing fixing** counts fixing cards short of one per color beyond the first.
- **Missing spells** counts spells short of a full deck for the pool's size, less one.

The weights were fitted to about 915,000 Premier Draft decks, comparing players of similar skill ([DeckScoreFit](../Tools/DeckScoreFit/README.md)). There are three exceptions. Fit's 0.55 comes from what drawing a card did to the odds of winning. The fixing weight comes from [which builds drafters chose](logs/deck-builder-before-after.md). The missing-spell weight is set by hand.

**Estimated record** (`[Est: 3.5 wins]`): the log odds of winning a game are `0.1503 + 0.05048 × (score − 75)`. The app turns that into expected wins in a Premier Draft (7 wins or 3 losses) or three best-of-three Traditional Draft matches.

---

## 4. Building Decks

Custom Deck, Suggest Deck and Sealed Studio share the `Deck` model in `src/deck.py`: one main deck and its sideboard, never using more copies than the pool has. The five basic lands are free. Snow-covered basics and Wastes are limited to the copies you drafted.

### 4.1 Suggest Deck

It builds these decks for each pair of the pool's four strongest colors, and ranks them by deck score:

- **Consistent:** the pair's best spells.
- **Splash:** up to three off-color cards of one color, where they rate above the pair's own. Each needs exactly one off-color mana symbol and a fixing source.
- **Soup:** the 23 best spells of any color, built once for the pool.

To choose a build's cards, a spell is rated 70% on its win rate in the pair and 30% on its overall rate. Splash and Soup cards from outside a pair use the overall rate.

- **16 lands:** if the first deck has 17 lands and a rated, unused spell fits its main colors, a version with that spell in place of a basic is shown second. The deck score can't compare the two.
- **What's shown:** up to five decks. The first, its 16-land version and the best Safe Core are always kept. Others must be within 5 points of the first and differ from every other deck by at least three cards.

### 4.2 Auto-Optimize

It tries every rated spell in the deck against every rated sideboard spell the deck can cast, makes the one-card swap that raises the deck score most, and repeats until none helps. It then lists the swaps.

- It doesn't change lands, and the simulation doesn't affect its choice.
- A deck from Suggest Deck keeps its original main colors, splash and pool size for scoring. In a deck you build or change by hand, the two colors with the most mana symbols are the main ones.

### 4.3 Auto Lands

It fills the deck to 40 cards with lands that match the mana symbols in its spells.

- Drafted lands that fit stay in. Extra ones go back to the sideboard, lowest rated first.
- Treasure makers, fetch lands and mana creatures count as fixing. Hybrid mana is paid with a color the deck already plays.
- Splash colors get a limited number of basics, so the main colors aren't starved.

### 4.4 Simulation

It plays 10,000 opening hands and draws with London mulligans, for decks of 40 cards or more. It reports how often you can cast spells on turns 2 to 4, and the chance of mana screw, mana flood and color screw. It doesn't change the deck score.

- Fetch lands need a target left in the library, and tapped lands pay from the next turn. Limits on how mana may be spent are ignored.
- Cards that only turn one color into another, such as Prophetic Prism, count for color but not as extra mana.
- The random seed is fixed, so the same deck always gets the same result.

### 4.5 Sealed Studio

It generates up to three decks from the pool: one in the pool's two strongest colors, that deck with a splash if one helps, and a low-curve deck in the next pair. You can edit them in a drag-and-drop view sorted by mana cost.

---

## 5. Post-Draft Recap

- **Pool grade** on a 100-point scale.
- **Steals and reaches:** when you took each card, against when it usually goes.
- **What the pool has most of:** creature types, card roles, strong commons and uncommons, and nonbasic lands.

---

## 6. Known Gaps and Open Questions

As of 2026-12-30. Results are points of game win rate, with the standard error in brackets. Most tests use two measures, and a change should pass both:

- **Draw luck:** what drawing the deck's cards did to the odds of winning. Which cards you draw is luck, so a good player can't make a card look better than it is.
- **Deck model:** a model of which finished decks win, fitted on real results. It knows the cards, colors and player, but drafters chose their decks, so it isn't an experiment.

**Registered** means the question and the pass mark were written down before the test. **Exploratory** means we looked at the data first, so treat it as a lead.

### 6.1 Known gaps

| Gap | What we know | Status |
|---|---|---|
| **Three-color decks** | The engine almost always drafts two colors. Fit to the pair adds about nothing in KTK, SNC and TDM. Players of equal skill win more with two colors there, but a version of the advisor kept to three colors did about as well or better in KTK and SNC: +0.5 and −0.1 on one deck model, +1.3 and +1.35 on another. It gained nothing in TDM. | Exploratory |
| **GIH WR misjudges kinds of cards** | Blue looks better than it plays, because better players draft it. Red cards, gold cards and rares look worse. A correction by color and rarity gained +0.50 (0.08) on the deck model but only +0.08 (0.13) on draw luck, so it isn't in the app (#345). [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) | Registered, not confirmed |
| **Which pair wins** | The engine follows the colors of your best cards, not which pairs win. At equal card quality, the pairs it ends in do about 1.0 point (0.1) worse than the ones players end in, in all 19 sets. | Exploratory |
| **Creatures and removal** | Not counted. A deck score that counts them drafted decks worth +0.45 and +0.30 on real results, where both had to reach 0.30, and sets disagreed widely. [Results](../experiments/2026-12-23-headroom-results/RESULTS.md) | Registered, not settled |
| **Synergy** | Not counted. Pairs of cards predicted wins slightly beyond the single cards, but under the pass mark. [Summary](../experiments/2026-12-23-headroom.md) | Registered, stopped |
| **Number of lands** | Neither score can compare 16 lands with 17. The difference in real games was too small to settle, so Suggest Deck offers both. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/deck-rules/experiments/2026-12-25-land-swap/RESULTS.md) | Not settled |
| **Lands in decks of three or more colors** | The deck score only counts missing fixing. It can't tell a good land from an ordinary one. | Not tested in general |
| **Other formats** | The weights and tests come from best-of-one Premier Draft with eight players. Traditional Draft, Pick-Two and Sealed use the same weights untested. | Not tested |

### 6.2 Open questions

1. **Should the advisor draft three colors in some sets?** This is the largest lead. It needs a registered test in KTK, SNC and TDM.
2. **Does the base score still need the pair's win rate?** It added 0 to +0.1, but that was measured without value to the deck. Fit now covers the same ground, so it may count twice. Test the engine with overall rates in the base score.
3. **Do fit and strong lands add up?** Each was tested without the other.
4. **Would a smaller color and rarity correction pass?** Only the full strength was tested. The amounts were also learned without counting fit, which overstates red cards, gold cards and rares.
5. **Should the pair's own strength count when choosing colors?** The gap above suggests so, but nothing has been tried.
6. **Is the standout bonus worth keeping?** It helps by about 0.05 points. The registered rule said to remove it as too small to matter; it is still in, because it is one line of code.

### 6.3 Tested and left out

Don't retry these without new evidence.

| Idea | Result |
|---|---|
| Marking down off-color cards in Pack 1 | No gain on any measure: −0.04 (0.04) on the deck model and −0.23 (0.04) on draw luck. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md) |
| Improvement when drawn and opening-hand win rate in the rating | On top of the color and rarity correction: −0.23 (0.18) on draw luck, +0.22 (0.13) on the deck model. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Counting three-color decks in fit | +0.09 (0.04) and +0.05 (0.05); not clearly better on both, even in KTK, SNC and TDM. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Fitting the deck score to each set | Not settled, and no sign that it works. [Results](../experiments/2026-12-28-set-facts/RESULTS.md) |
| Reading signals about open colors | Pack 1 predicts 2% to 7% of how colors flow later, worth about 0.05 points. Exploratory. |
| Rating empty deck slots below an average card | Drafts worse decks. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/replacement-level/experiments/2026-12-25-replacement-level/RESULTS.md) |

### 6.4 How much is left

An advisor that knew every pack in advance, and built the deck our models like best, gained +2.7 points on the deck models and +0.9 (0.4) on draw luck. That is a ceiling, because nobody can see future packs. Our guess is that about 1 point at most can still be reached. This was exploratory, and the models are least reliable for decks unlike the ones people play.
