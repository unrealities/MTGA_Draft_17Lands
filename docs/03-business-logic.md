# Business Logic & Scoring Specification: "Compositional Brain" (v6.0)

**Engine version:** 6.0 (app 4.41, plus fit to the color pair and the color and rarity correction)

This describes how the app scores today. Rules that were removed, and the tests behind that, are in this file's git history and the release notes. What the engine is missing, and what to test next, is in [Known Gaps and Open Questions](06-known-gaps.md).

## 1. Introduction

### 1.1 Philosophy

The v6.0 engine drafts a deck, not a pile of good cards. The question behind every pick is how much the card will help the deck you end up playing.

Version 5.5 replaced fixed rules with a model that adapts to your draft. Version 6.0 takes that further. Older versions told you what a deck should look like: so many creatures, so many 2-drops, enough removal. This one builds the best deck your pool can make, with and without the card, and compares the two. What your deck needs comes out of that comparison instead of a checklist.

- **Results come before rules of thumb.** Win rates from real games are the starting point. We test rules by simulating thousands of drafts, and drop most of those that don't lead to better decks, however sensible they sound.
- **Power first, then colors.** Early on, the engine takes strong cards and leaves your colors open. As a color pair forms, it gives more weight to how cards do in that pair, and from Pack 2 it marks down cards you can't easily cast. It never locks you in: a new color can still take over if the cards are there.
- **Your deck is the context.** The same card can be a great pick for one pool and a poor one for another, because part of its score is what it adds to the deck it would join.
- **Simple beats clever.** A few parts do nearly all the work, and each one can be explained. More complex models predicted which finished decks win, but haven't been shown to draft better ones.
- **Say what we don't know.** Estimates are labeled, the chance of a card coming back is shown but not scored, and what the engine can't see is [written down](06-known-gaps.md).

### 1.2 What's left and what it's worth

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
| **Color and rarity correction** | Moves a spell's GIH WR | about +0.2 | Moves a spell's GIH WR | Not measured |
| **Win rate in the pair** | In the base, once you have a pair | about +0.08 | Not counted | |
| **Standout** | 10 per standard deviation above the pack | 0 to +0.05 | Not counted | |
| **Missing spells** | Through value to the deck | Not measured alone | −10 each | None in a finished deck |

All impacts are points of game win rate, but the two columns measure different things:

- **Impact on drafted decks:** how much better the advisor's decks are with the part than without it, in simulated drafts of 19 sets. The parts overlap, so don't add them up. Sources: [colors and value to the deck](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md), [fit](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md), [strong lands](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/land-regrade/experiments/2026-12-29-land-regrade/RESULTS.md), [standout](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/standout/experiments/2026-12-29-standout/RESULTS.md), [fit, strong lands, pair win rate and standout together](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/open-questions/experiments/2026-12-30-open-questions/RESULTS.md).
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
- **Corrected for color and rarity:** GIH WR misjudges some kinds of cards. Better players draft more blue, which makes its cards look better than they play, and red cards, gold cards and rares look worse. So wherever the app scores a spell, its overall and pair rates move by its color (white +0.35 points, blue +0.08, black +0.28, red +0.59, green +0.39, gold +0.45) plus its rarity (uncommon +0.18, rare or mythic +0.93), less the set's average move by games in hand. Each spell contributes its games once across all printings. The average spell stays put, and lands don't move. The amounts are half of what drawing the cards did to the odds of winning in 19 sets: at half strength the advisor drafted better decks, and at full strength that wasn't shown. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-version/experiments/2026-12-31-combined-version/RESULTS.md)
- **No win rate yet:** 17Lands hides a card's rate until it has 500 games in hand. Until then the app estimates it from the average pick: the set's average, plus 0.25 standard deviations for each pick the card goes earlier than 4.5, or minus as much for each pick later. Tables still show "-". An estimate isn't corrected, because the average pick already favors rares.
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

- **Card quality** is the average rating of the deck's spells, in standard deviations from the set's average. A spell's rating is its overall GIH WR, corrected for color and rarity (section 2.2), or the estimate for it, plus 0.55 × its fit.
- **Fit** is how much better or worse a spell does in the deck's color pair than overall, less the pair's average of that, times `n / (n + 1000)` for `n` games in the pair. So a strong pair lifts no card. Fit uses the two main colors with the most mana symbols, excluding declared splashes. With fewer than two main colors, fit is zero. Each spell counts once toward the pair average and the 200-game minimum, even when it has several printings.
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

It generates up to three decks from the pool: one in the pool's two strongest colors, that deck with a splash if one helps, and a low-curve deck in the next pair. The shells use the same scoring rules as Suggest Deck. A main color that no spell needs drops out of the score. You can edit the decks in a drag-and-drop view sorted by mana cost.

---

## 5. Post-Draft Recap

- **Pool grade** on a 100-point scale.
- **Steals and reaches:** when you took each card, against when it usually goes.
- **What the pool has most of:** creature types, card roles, strong commons and uncommons, and nonbasic lands.
