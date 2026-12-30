# Business Logic & Scoring Specification: "Compositional Brain" (v6.0)

**Engine version:** 6.0 (app 4.41, plus fit to the color pair) | **Architecture:** win rates, castability and value to the deck

## 1. Current Setup

The engine scores each card in a pack from its 17Lands win rate, whether you can cast it, and how much it adds to the best deck your pool can build. This section is the whole setup at a glance. Sections 2 to 10 give the details, and [section 14](#14-known-gaps-and-open-questions) lists what we know is missing.

**What changed since 5.5:** most hand-set rules are gone: quotas for creatures, removal, 2-drops and fixing, the curve and synergy multipliers, the wheel and signal bonuses, and splash allowances. Where we tested removing them, decks came out about as good. Value to the deck took over their job. It now counts strong lands and how well a card fits the deck's color pair.

### A. Pick score

`score = (base + standout) × castability + value to the deck`

| Part | Setting | Section |
|---|---|---|
| **Base** | 50 at the set's average GIH WR, plus 15 for each standard deviation above it. Uses the card's win rate in your color pair once you have one, and its overall rate before that. | 3 |
| **Standout** | 10 for each standard deviation above the pack's average, if the card is more than 0.5 above it | 8 |
| **Castability** | `1x` in your colors, and for every card in Pack 1. From Pack 2, `0.3x` off color, or `0.01x` for two or more off-color pips with fewer than two fixing cards. | 4 |
| **Value to the deck** | How much the card raises the deck score of the pool's best quick build. Never below zero, then rescaled to the spread of the pack's scores (weight `1.0`). | 9 |

### B. Deck score

`75 + 12 × card quality + color adjustment − 2.5 per missing fixing card − 10 per missing spell`

It ranks Suggest Deck's builds and drives Auto-Optimize, Sealed Studio and value to the deck. One deck score point is about 1.3 points of game win rate.

| Part | Deck score | Game win rate |
|---|---|---|
| One card with a GIH WR 4 points higher (about 1 standard deviation) | +0.5 | +0.7 |
| One card with 1 more point of fit to the deck's pair | +0.07 | +0.1 |
| Splash | −1.5, and −0.4 per splash card | −1.9, and −0.5 per card |
| Three main colors | −3.3 | −4.2 |
| Four colors, or three and a splash | −5.0 | −6.3 |
| Each missing fixing card, with three or more colors | −2.5 | −3.2 |
| Each missing spell | −10 | −12.6 |

The last two weights aren't fitted to game results. The fixing weight comes from which builds drafters chose, and the missing-spell weight is set by hand.

### C. Where they agree and differ

| | Pick score | Deck score |
|---|---|---|
| **Win rate** | The card's rate in your pair, once you have one | Overall rate, plus 0.55 × fit to the pair |
| **Off-color cards** | Multiplied down from Pack 2 | A fixed price for a splash or an extra color |
| **Compared with** | The other cards in the pack | The set's average card |
| **Strong lands** | Through value to the deck | Not counted, except when working out value to the deck |

Suggest Deck uses a third version to choose which cards go in a build: 70% pair rate and 30% overall. Rating cards one way in every step was tested, and it gained slightly less than fit in the deck score alone ([results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/one-rating/experiments/2026-12-29-one-rating/RESULTS.md)).

Neither score looks at the mana curve, the number of creatures or removal spells, or the number of lands.

### D. What each part is worth

Points of game win rate from simulated drafts, each measured with the part and without it:

| Part | Worth | Measured in |
|---|---|---|
| Castability, with the standout bonus | +1.4 to +1.7 | [ladder](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md) |
| Value to the deck, before fit and strong lands | +0.5 to +0.65 | [ladder](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md) |
| Fit to the color pair | about +0.3 | [combined rating](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Strong lands | about +0.1 | section 9 |
| Pair win rate in the base score | 0 to +0.1 | [ladder](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md) |
| Standout bonus alone | about +0.05 | [standout](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/standout/experiments/2026-12-29-standout/RESULTS.md) |

Everything adds to the overall GIH WR, so that has no number of its own. The parts come from different tests and overlap, so don't add them up.

---

## 2. Lane Detection

The engine doesn't lock in colors from the first few picks. Every pick updates the weight of each color, and recent picks count more.

- **Weight:** each card in the pool adds `max(0.2, 1 + 2z) × recency` to each of its colors, where `z` is its GIH WR in standard deviations from the set's average. Cards more than one standard deviation below average add nothing.
- **Recency:** from `1.0x` for the first card taken to almost `3.0x` for the latest.
- **Up to 14 cards:** a color is a main color once its weight reaches 2.5.
- **From 15 cards:** the two colors with the most spells are main colors, and so is any color with at least 15% of the color count.
- **Your pair** is the two main colors with the most weight. With fewer than two main colors there is no pair yet, and cards are scored on their overall rate.

---

## 3. Archetype Gravity (Pair Performance)

Once your pool has a color pair (section 2), the engine rates cards by how they do in that pair instead of over all decks.

- **Pair win rate.** The Advisor weights a card's rate in the leading pair by `n / (n + 1000)`, where `n` counts games in hand. The remaining weight goes to the overall rate. At 500 games the pair contributes one third, at 9,000 it contributes 90%. An explicit zero gives the pair no weight. Older datasets supply `gih` when `samples` is absent. Without either count or an overall rate the pair rate stays unchanged. A missing pair rate falls back to the overall rate. Suggest Deck uses the same adjusted pair rate when rating spells, with its existing 70% pair and 30% overall blend when both are available.
- **Cards with no win rate yet:** 17Lands hides a card's win rate until it has 500 games in hand, so on a set's first day most cards have none. Such a card is scored at an estimate from its average pick: the format's mean plus 0.25 standard deviations for each pick it goes earlier than 4.5, or minus as much for each pick later. Lane detection, value to the deck and Suggest Deck use it too. Tables still show "-", and the card's reasons say **Win rate estimated from average pick**. In simulated drafts of 400 17Lands drafts in each of 15 sets, with first-day ratings, decks came out 1.4 win rate points better on the deck score and 1.7 on a second model of deck strength (standard error 0.4). From the second day on the difference was too small to tell from zero.
- **Removed ramp (after 4.38):** The pair's edge over the overall rate used to be weighted 0.65 at a pack's first pick, rising to 1.3 at the 15th. In simulated drafts of 1,000 17Lands drafts in each of 19 sets, decks came out as good without the ramp: -0.004 win rate points on the deck score and -0.001 on a second model of deck strength.
- **Where it counts:** The pair's win rate enters the score through this base score, and a card's fit to the pair counts again in its value to the deck (section 9). There is no other bonus for cards that do better in the pair than overall. When the pair's rate moves a card's score by 5 points or more (a third of a standard deviation), its reasons say so, for example **Better in UB (+6.2)** or **Worse in UB (-5.4)**.

---

## 4. Color Commitment and Castability

Since 4.33, Pack 1 has no off-color castability penalty, including late picks
and gold cards. The pair's win rate still influences scores. Cards
castable in the detected lane no longer get a bonus (`1.1x` through 4.39).
In simulated drafts of 1,000 17Lands drafts in each of 19 sets, decks came
out about as good without it: -0.004 win rate points on the deck score and
-0.009 on a second model of deck strength.

From Pack 2 onward, the top two lane colors define off-color requirements.
Off-color cards receive `0.3x` ("Off-Color"), with one exception: a card with
two or more off-color pips, when the pool has fewer than two fixing cards,
receives `0.01x` ("Uncastable (Double Pip)") and no value to the deck
(section 9). A card without a printed cost counts as one pip. Hybrid
requirements are checked per symbol, as described in
[hybrid-mana.md](hybrid-mana.md).

The `0.3x` replaces `0.05x` in Pack 2, `0.01x` in Pack 3 and the `0.3x`–`0.45x`
splash allowances for bombs, premium removal and cards with specific fixing.
Value to the deck prices splashes itself. The double-pip rule is unchanged
from 4.36.

**Evidence:** both advisors drafted 500 fresh drafts in each of 19 sets, and
the decks were graded on ratings from other games. Against 4.36, these rules
changed the average deck by +0.002 win-rate points (SE 0.006) on the deck score
and +0.003 (SE 0.007) on a judge that also counts creatures and removal: no
measurable difference. Rank regret did not change measurably (+0.8 SE). Every
set passed the study's per-set check, which fails a set only when both judges'
95% upper bounds are below −0.05 points. That does not mean every set improved:
the deck score's estimate was below zero in 10 of the 19 sets.

Dropping the double-pip rule as well read slightly higher (+0.011 and +0.028),
but an unfixed double-pip card then topped 0.33% of drafters' packs from
Pack 2, against 0.02% with the rule and in 4.36. The rule stays, to keep
hard-to-cast cards off the top of live advice. The `0.3x` is tested only with
value to the deck: without it, an off-color bomb in Pack 2 or 3 is marked down
less than before.

---

## 5. Compositional Math & Dynamic Needs

Modern Limited is dictated by "Mana Velocity" and "Mana Stability."

- **Removed penalties (4.33):** Curve Too Heavy (`0.7x` after four 5+ mana cards) and Removal Saturated (`0.8x` after six removal spells) no longer affect scores.
- **Pool needs:** Only a card's value to the deck (section 9) looks at what the pool is short of: playables in its colors, and fixing for a deck of three or more colors. Creatures, removal and 2-drops have no quota.
- **Removed multipliers (after 4.38):** From Pack 2 the engine also multiplied creatures (`1.25x`), fixing (`1.4x`), removal (`1.3x`) and 2-drops (up to `1.5x`; `1.1x` in Pack 1) when the pool was short of them, with "Critical: Needs ..." reasons. In simulated drafts of 1,000 17Lands drafts in each of 19 sets, decks came out as good without them: +0.04 win rate points on the deck score and +0.02 on a second model of deck strength.

---

## 6. Wheel Chance (Shown, Not Scored)

The engine estimates each card's chance of coming back from its ALSA and its rank in the pack, and shows it in the Wheel column. It doesn't change the card's score. Packs with fewer than 9 cards, and picks 9 and later, show no chance. The existing curves assume eight-player, one-card picks: Pick-Two and other pod sizes show no percentage until a suitable model exists. This does not disable the scanner's pack-return tracker.

Replays of 15,000 17Lands drafts showed that value over replacement, the late-signal bonus, the wheel multiplier, the signal tie-breaker and the pack 3 deck-improvement bonus didn't change the advisor's picks or how following it related to winning, so the engine no longer uses them (v4.28). The Open Lanes panel still shows lane signals.

---

## 7. Semantic Role Analysis (Interaction)

The app parses Scryfall community tags to understand a card's functional role. The artifact, graveyard and counters synergy multipliers and their three ETL tag queries were removed in 4.32 because those tags were absent from the checked datasets. Custom datasets carrying those tags no longer receive the corresponding bonuses.

---

## 8. Power Bonus

- **Logic:** A card more than 0.5 standard deviations above the pack's average GIH WR gains 10 points per standard deviation.
- **Removed IWD bonus (after 4.38):** Cards with a Z-Score above 1.0 and an Improvement When Drawn (IWD) above 4.5% used to get `1.15x` this bonus and a "TRUE BOMB (High IWD)" label. In simulated drafts of 1,000 17Lands drafts in each of 19 sets, decks came out as good without it: +0.005 win rate points on the deck score and +0.003 on a second model of deck strength.

---

## 9. Value to the Deck

The score also asks how much each card would add to the deck the pool can make.

- **Deck value:** V(pool) is the deck score (section 10C) of the best of Suggest Deck's quick builds for the pool. These are the consistency and greedy builds for each leading color pair, plus the soup build (`draft_builds()` in `src/advisor/builds.py`, which Suggest Deck also ranks). The curve build was dropped after 4.38: in simulated drafts of 1,000 17Lands drafts in each of 19 sets, decks came out as good without it (-0.000 win rate points on the deck score, +0.002 on a second model of deck strength). Splash colors are priced as Suggest Deck prices them. A card's value to the deck is V(pool + card) − V(pool).
- **Empty slots:** The pool is always padded with 23 stand-in cards, a deck's worth of spells. Each is a colorless 3-mana creature rated at the set's average GIH WR. A card adds value when it beats an average card, fits the pool's colors, and does well in the deck's color pair (section 10C).
- **Strong lands:** The deck score can't see nonbasic lands in a deck of one or two colors, so V adds what its strong lands are worth (`land_value.py`): 0.80 deck score points for each win rate point a land adds beyond 0.20. What a land adds over a basic comes from how many of the deck's colors it makes and its IWD. An ordinary dual adds 0.18, so it gets nothing; neither do lands that fetch a basic, nor lands that make only colors the deck's spells don't ask for. Colorless utility lands count, and so do lands whose mana of any color can be spent only on some spells; they are treated as colorless. A limit on another of the land's abilities, such as "Activate only as a sorcery", doesn't matter. An unrated land gets its kind's average. Decks of three or more colors are left alone, since the deck score prices their fixing.
- **No negative values:** A card can be left out of the deck, so a deck value below zero counts as zero.
- **Blend.** Basic lands and spells marked **Uncastable (Double Pip)** keep their original scores. For the remaining distinct cards, multiply each deck value's z-score by the standard deviation of the original scores (weight `1.0`). If all scores are tied, use a scale of one point. Cards without a value keep their scores. Equal deck values leave the order unchanged. Moves of at least five points appear in the card's reasons, for example **Better for the deck (+7.4)**. Scores can drop below zero.
- The experiments below measured the original blend before the 4.36 exclusions for basic lands and uncastable spells.
- **Evidence:** 17Lands ratings were split by draft into two halves. With and without this term, the advisor drafted 500 fresh drafts per set in 19 sets on one half, and the other half judged its decks (run 46734820138). Weight 1 raised the simulated decks' win rate by 0.80 points (45 standard errors), positive in every set. Rerun on 4.35, with the helper as released, every draft's result repeated (run 47402320882). Rank regret, which measures how far below the advisor's top card the drafters' own picks fell, did not get worse (−1.2 SEs). The deck score values nonbasic lands at zero in a deck of two colors or fewer, and the term drafts about one fewer land card per draft. Priced by their 17Lands draw effect against the basics they replace (run 46782062870), the lands its decks give up cost 0.27 points, so the gain net of lands is 0.53 points (24 SEs). Strong lands were added later (below).
- **Padding and zero floor:** Through 4.40 the padding faded from 22 cards at the first pick to none at the last, and values could be negative. In 1,000 simulated drafts in each of 19 sets, the two changes together raised the drafted decks' win rate by 0.08 points on the deck score (14 standard errors) and by 0.11 to 0.13 on three other models of deck strength. Together they beat either change alone, and rank regret didn't move. Rating the stand-in cards below average, as a true replacement card would be, drafted worse decks (`experiments/2026-12-25-replacement-value` on the research branch).
- **Strong lands, evidence:** Land worth was measured in 12.2 million 17Lands games in 17 sets, by comparing games where the same deck happened to draw more or fewer of its nonbasic lands (`experiments/2026-12-26-land-value`). The decks of 1,000 simulated drafts in each of 19 sets (run 51993264805) were then graded on the half of each set's games the advisor didn't draft from (`experiments/2026-12-29-land-regrade`). Counting strong lands raised their win rate by 0.12 points (standard error 0.04): the lands add 0.28 and the spells given up cost 0.16. Two models of deck strength fit on game results agree (+0.07 and +0.12, standard errors 0.03). The gain is largest in sets with strong lands (about +0.5 or more in LTR and MSH) and near zero in sets without them; no set is clearly worse on the main measure. In the original run, with two earlier models, counting every land's full worth gained slightly less and was clearly worse in two sets, and a stronger or weaker weight for value to the deck didn't clearly help (`experiments/2026-12-26-land-bonus`).
- **Cost.** About 0.25 s per pick on average (0.6 s at the 95th percentile). A refresh can reuse the last calculation when the metrics object, pool and pack are unchanged. A change to a copy count or a card's ratings invalidates the calculation.

---

## 10. Interactive Deck Building & AI Optimization

Custom Deck, Suggest Deck and Sealed Studio share `src/deck.py`. A `Deck` is one main deck plus its sideboard, and every edit returns a new one. Plains, Island, Swamp, Mountain and Forest are free: they can always be added, disappear when removed, and are never listed in a sideboard or its export, even if they were drafted. Snow-covered basics and Wastes are limited to the copies in the pool, like any other card. If the deck is edited while Custom Deck simulates or optimizes it, the result is discarded and the panel asks to run it again.

### A. Frank Karsten Mana Base Engine ("Auto-Lands")

Auto Lands assigns basic lands to meet the deck's colored mana requirements.

- **Pip Volume Calculation:** Counts the exact number of specific colored mana symbols.
- **Universal Fixer Detection:** Explicitly identifies Treasure-makers, Fetchlands, and "Any Color" dorks.
- **Hybrid Mana Resolution:** Pays hybrid mana (e.g., `{W/U}`) with a color the deck already plays; `{2/U}` and `{U/P}` never force a color. Castability, splash checks, mana allocation, deck labels and the color requirements shown in the deck stats share these rules; see [hybrid-mana.md](hybrid-mana.md).
- **Allocation.** Custom Deck and Sealed Studio call `Deck.auto_lands`. It fills `max(0, 40 − spell copies)` land slots. Drafted lands that fit stay in the deck, including snow-covered basics and Wastes. Excess lands return to the sideboard, starting with the lowest overall rating. Retained snow basics contribute one source each before the five free basics are allocated. A missing printed mana cost contributes one pip per listed color, including a fourth color in a Soup build. Custom Deck applies the lands immediately and simulates the result in the background.
- **Splash Starvation Protection:** Strictly caps basic land allocations for splash colors to prevent main-color starvation.

### B. Monte Carlo Simulation

Evaluates the user's custom deck by running a **10,000-game Monte Carlo simulation**.

- Simulates every card copy for decks of 40 cards or more; larger decks are no longer truncated to 40 (4.33). Decks smaller than 40 are not simulated.
- Applies pro-level London mulligan heuristics.
- Calculates probabilities for `cast_t2/t3/t4`, Mana Screw, Mana Flood, and Color Screw.
- **Land abilities (4.37)** determine the colors available for a spell. Each fetch land needs a distinct eligible target still in the library. A search for a Forest can find a typed dual, while a search for a basic Forest cannot. The simulator chooses fetch targets and colors for each spell independently. A land that enters tapped, or fetches a land that does, pays only from the turn after it is played. The simulator ignores spending restrictions and the effect of a search on later draws. See [Hybrid Mana](hybrid-mana.md).
- **Mana filters** (Prophetic Prism, Chromatic Star), whose mana abilities cost as much mana as they make, count toward the colors a deck can cast but not toward its mana. Signets, Sol Ring, mana dorks and Treasure makers stay ramp.
- **Repeatable results:** Every deck uses the same fixed random seed, and cards are put in a canonical order first, so a deck always gets the same results and card order or names don't change them.

### C. Deck Score & Estimated Record

The deck builder ranks its candidate builds by a deck score:

`75 + 12 × card quality + color adjustment − 2.5 per missing fixing card − 10 per missing spell`

- **Card quality** is the mean rating of the deck's spells, in standard deviations from the format mean. A spell's rating is its overall win rate plus 0.55 of its fit to the deck's color pair (below). A card 17Lands doesn't rate yet counts at its estimate (section 3); the scorer uses its rating fallback when there is none. The builders also use pair win rates to choose cards within a pair.
- **Fit to the color pair (after 4.41):** how much better or worse a spell does in the pair than overall, less the pair's average of that by games in hand, times `n / (n + 1000)` for `n` games in hand in the pair. A strong pair therefore lifts no card, and builds of different pairs stay comparable. The pair is the deck's first two colors; a deck of one color gets no fit. Value to the deck (section 9), Suggest Deck, Auto-Optimize and Sealed Studio all use this score. The weight of 0.55 comes from what drawing a card did to the odds of winning: a point of fit was worth about 0.55 points of overall win rate. In three runs, each on 500 new drafts in each of 19 sets, with drafting and grading on separate halves of the games, it raised the drafted decks' win rate by about 0.3 points on two models fitted to real results (the last run: +0.31, standard error 0.05, and +0.30, standard error 0.05). In KTK, SNC and TDM, where three-color decks are common, it did about nothing. See `experiments/2026-12-29-combined-rating` on fork branch `exp/combined-rating`.
- **Color adjustment** is 0 for up to two colors with no splash, −1.5 plus another −0.4 per splash spell copy for up to two main colors with a splash, −3.3 for three main colors, and −5.0 for three main colors with a splash or at least four main colors. A spell counts once per copy if its card colors include any declared splash color. The splash terms appear together in the deck's score notes.
- **Missing fixing:** for decks of 3+ colors, fixing cards short of one per color beyond the first.
- **Missing spells:** spells short of a full deck for the pool size, less one.

The weights were fit to about 915,000 17Lands Premier Draft decks over twenty sets, comparing players of similar skill (`Tools/DeckScoreFit`). Curve, evasion, tribal and supported-domain adjustments were worth about zero once card quality was counted, so the score leaves them out. Version 4.33 switched the fit to overall ratings and removed the supported-domain bonus. Version 4.34 uses decks of up to two colors as the baseline and refits the color adjustments and score-to-record calibration. The missing-fixing weight is fit instead to which candidate builds drafters chose; see [the deck builder's suggestions before and after](logs/deck-builder-before-after.md).

Since 4.33, the Monte Carlo simulation's rates are shown with each build and don't change its score; color screw, mana screw and flood penalties are removed.

Draft suggestions generate Consistent, splash and Domain / Soup candidates; the Tempo candidate is removed in 4.33. In the splash build, off-color cards compete with the pair's own on rating, up to three cards. Each needs exactly one mana symbol outside the pair and a fixing source for it. A pair gets no splash build if none of them makes the deck. Through 4.39 the best one always replaced the 23rd spell. On 95,000 17Lands pools from 19 sets, this rated about 0.05 win rate points better by two models of deck strength, on average over all decks. The soup build takes the 23 best rated spells of any color. Through 4.40 cards that fix mana got 5 points extra there; without that it rated about 0.03 points better, with 1.9 points more color screw in the decks it changed. The best Safe Core is labeled but stays in score order; it is no longer promoted to first place. Sealed Studio still generates its Aggro/Tempo shell using the quick curve builder.

For a first deck with **17 lands**, Suggest Deck offers a **16-land alternative** if a rated, unused spell fits its main colors and a basic can be replaced. It takes the highest-rated eligible spell, retains nonbasics, allocates basics again and recalculates the label and color identity. It appears second because Power does not compare land counts.

The dropdown shows up to **five decks** after evaluation. Progress messages count all candidates, including ones that will be filtered out. The leader, its 16-land alternative and the best Safe Core have reserved places when available. Other builds must differ by at least three cards from every accepted standard build and be within five Power of the leader.

The **estimated record** (`[Est: 3.5 wins]`) converts the score to game-win log odds using `0.1503 + 0.05048 × (score − 75)`. It then estimates wins in a Premier Draft event that ends at 7 wins or 3 losses, or in three best-of-three Traditional Draft matches.

Version 4.35 adds a deck-value helper for advisor development. For each distinct card in a pack, it measures how much adding one copy changes the pool's best quick-build score. It tries consistency, splash and soup builds (and a curve build through 4.38). The pool is padded with 23 colorless three-mana creatures rated at the set mean (through 4.40, with 22 before the first pick, falling to zero by the last). Both sides of a comparison use the same fillers. Stacked pool entries contribute every copy, and a supplied tier list can rate a card that lacks win-rate data. Live draft picks blend it into the advisor score (section 9).

### D. On-Demand AI Auto-Optimizer

The Auto-Optimize button makes one-spell upgrades, **Power Up**, until none helps, in a background task.

- The optimizer tries every rated main-deck spell against every rated sideboard spell the deck's spell colors can cast, a splash included. A spell is rated if it has a GIH win rate over all decks or in the pair of the two colors with the most mana symbols; spells with neither are never swapped.
- It makes the one-copy swap that raises Power most, then starts again from the new deck, its colors and its sideboard. It stops when no swap raises Power. The result names every swap.
- A deck imported from Suggest Deck keeps its original scoring inputs for every candidate and the starting deck. This preserves the build's preferred colors for hybrid mana, its main and splash colors, and its pool size. For example, a Soup build can have three main colors. Editing lands and running Auto-Optimize again preserve these inputs.
- For a manually built deck, or after the user manually moves a spell between the deck and sideboard, the score treats the two colors with the most mana symbols as main and any others as splashes.
- No simulation chooses the swap. The resulting deck is simulated over 10,000 games for display.
- Through 4.40 it tried only the five lowest-rated deck spells against the five highest-rated sideboard spells. On 95,000 17Lands pools from 19 sets, trying them all rated 0.15 win rate points higher on drafters' decks (0.10 to 0.19), by the same two judges as below, and changed 45% of the results (`experiments/2026-12-25-deck-rules` on the research branch).
- In 4.37 the button made one swap a press. On 85,000 17Lands pools from 17 sets, swapping until none helps rated 0.67 win rate points higher on drafters' decks (3.7 swaps on average) and 0.03 higher on the deck Suggest Deck shows first (0.9 swaps), by the same two judges as below. These are model estimates, not game results (`experiments/2026-12-20-optimize-repeat` on the research branch).
- Through 4.36 the button exchanged only the lowest-rated spell for the highest-rated one, whatever that did to the deck score. Graded on 166,994 17Lands pools from 17 sets by two linear judges of deck strength fit to game results, that gained 0.46 win rate points on drafters' decks and lost 0.11 on the deck Suggest Deck shows first. The initial score-based search gained 0.64 and 0.09 respectively (`experiments/2026-12-19-auto-optimize`). That experiment predated preservation of imported decks' scoring inputs.
- Through 4.34 the button simulated up to six kinds of one-card change (Power Up, Curve Lower, 16 or 18 lands, Fix Mana Base, Optimize Mana) over 500 games each and kept the best by a weighted fitness. On 346,299 17Lands decks from 19 sets, always making the Power Up swap raised the deck score by 0.75 win rate points [0.70, 0.79] more than that. A rerun on 345,704 fresh decks repeated it with the guard: +0.75 [0.71, 0.80] over the old button. The guard blocks a swap in 0.84% of decks; on those the plain swap lowered the score by 0.16 on average. A second rerun on 4.34's deck score (with the splash price), 208,567 more fresh decks from 14 sets, gave +0.72 [0.68, 0.77]; the guard blocked 0.95% of swaps, which lowered the score by 0.17 on average. The deck score can't price lands, so the land swaps that were dropped are unjudged; Auto Lands handles the mana base.

---

## 11. Post-Draft Analysis & Dashboard

Transitions into a Post-Draft Recap tracking:

- **Holistic Pool Grading:** Evaluated on a realistic 100-point scale.
- **Steals & Reaches:** Compares exact Pack/Pick against global ALSA/ATA.
- **Tribal Synergy:** Dynamically queries the MTGA SQLite database for `SubType` enumerators to highlight tribal synergies.

---

## 12. Sealed Studio & Shell Generation

Added in v4.15, the application includes a dedicated workspace for Sealed deckbuilding.

- **AI Shell Generator.** Sealed Studio can generate up to three builds from the pool.
  1. **Safe 2-Color:** The best 2-color pair, built from its strongest playables.
  2. **Greedy Splash:** Adds the best off-color cards of one color where they rate above the pair's own, and the pool's useful fixing lands. It is left out if none does. Its score uses the same splash adjustment as draft suggestions.
  3. **Aggro/Tempo:** Filters the secondary best color pair through a strict CMC penalty to build a low-to-the-ground deck.
- **Visual Deckbuilder:** A 1-to-1 recreation of the MTGA client's column-based (CMC sorted) drag-and-drop workspace, complete with real-time image caching via the `ThreadPoolExecutor`.
- **Deck edits:** The active build is edited as a `Deck` (`src/deck.py`), one main deck plus its sideboard. Moving a card takes copies from the other side, so a build never uses more copies than the pool has. The deck stats count every copy.


## 13. Evidence and Historical Rating Models

The [six-rule experiment](../experiments/2026-11-03-rule-targets/RESULTS.md)
adds creature, removal and early-play shortfall tests to the original three
rules. Its supported associations do not establish the advisor's multiplier
sizes or show that the thresholds themselves improve picks.

The [rating experiment](../experiments/2026-11-03-rating-parts/RESULTS.md)
compares predictions for held-out two-color decks with folds grouped by draft.
The [pair-parts experiment](../experiments/2026-11-08-pair-parts/RESULTS.md)
separates a pair's overall level from a card's fit within it. Whole-deck
prediction and within-pack ranking answer different questions; these results
do not directly prescribe replacement pick weights.

[DeckScoreFit](../Tools/DeckScoreFit/quality.py) retains the historical
`engine` and `no-shrinkage` variants to reproduce published reports. The
pre-4.32 `engine` shrinks the pair rate toward the overall rate for small
samples. `no-shrinkage` skips that step but still blends 95% of the pair rate
with 5% of the overall rate. At every pick, the live advisor counts a pair
rate from n games by n / (n + 1,000) and the overall rate for the rest
(section 3).

The [19-set study](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/simplify-four/experiments/2026-12-23-simplify-four/RESULTS.md)
tested the pair weighting, IWD bonus, on-lane bonus and curve build removals
individually and together. Version 4.39 dropped the other three and kept the
1.1× on-lane bonus, a mix the study did not measure. Version 4.40 removes
that bonus too. It also changes the treatment of small samples and unrated
cards, so the study's results for removing all four do not measure the
entire 4.40 release.

The [joint-removal replay](../experiments/2026-11-15-joint-removals/RESULTS.md)
compares the combined simplifications with an earlier engine. Its pools used
card-column order, and whole-format ratings include the replayed drafts.
The [lane-accuracy experiment](../experiments/2026-11-15-lane-accuracy/RESULTS.md)
measures agreement with the colors drafters played, not the best possible colors.
It identified the pool-order discrepancy fixed in AdvisorReplay for 4.33.
The live lane rule is unchanged; a stronger card-count yardstick in this
experiment is not a shipped replacement.

AdvisorReplay's holdout mode compares ratings rebuilt from the same game dump
with and without the sampled drafts' games. Its draft simulation lets each
advisor pick from the logged packs, models wheel swaps, and uses the base scorer
to grade both resulting decks. The simulation reports estimated game win rates
under those assumptions. See the [AdvisorReplay guide](../Tools/AdvisorReplay/README.md).

## 14. Known Gaps and Open Questions

As of 2026-12-30. Results are points of game win rate, with the standard error in brackets. Most tests use two measures, and a change should pass both:

- **Draw luck:** what drawing the deck's cards did to the odds of winning. Which cards you draw is luck, so a good player can't make a card look better than it is.
- **Deck model:** a model of which finished decks win, fitted on real results. It knows the cards, colors and player, but drafters chose their decks, so it isn't an experiment.

**Registered** means the question and the pass mark were written down before the test. **Exploratory** means we looked at the data first, so treat it as a lead.

### A. Known gaps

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

### B. Open questions

1. **Should the advisor draft three colors in some sets?** This is the largest lead. It needs a registered test in KTK, SNC and TDM.
2. **Does the base score still need the pair's win rate?** It added 0 to +0.1, but that was measured without value to the deck. Fit now covers the same ground, so it may count twice. Test the engine with overall rates in the base score.
3. **Do fit and strong lands add up?** Each was tested without the other.
4. **Would a smaller color and rarity correction pass?** Only the full strength was tested. The amounts were also learned without counting fit, which overstates red cards, gold cards and rares.
5. **Should the pair's own strength count when choosing colors?** The gap above suggests so, but nothing has been tried.
6. **Is the standout bonus worth keeping?** It helps by about 0.05 points. The registered rule said to remove it as too small to matter; it is still in, because it is one line of code.

### C. Tested and left out

Don't retry these without new evidence.

| Idea | Result |
|---|---|
| Marking down off-color cards in Pack 1 | No gain on any measure: −0.04 (0.04) on the deck model and −0.23 (0.04) on draw luck. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/lean-and-rarity/experiments/2026-12-29-lean-and-rarity/RESULTS.md) |
| Improvement when drawn and opening-hand win rate in the rating | On top of the color and rarity correction: −0.23 (0.18) on draw luck, +0.22 (0.13) on the deck model. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Counting three-color decks in fit | +0.09 (0.04) and +0.05 (0.05); not clearly better on both, even in KTK, SNC and TDM. [Results](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/combined-rating/experiments/2026-12-29-combined-rating/RESULTS.md) |
| Fitting the deck score to each set | Not settled, and no sign that it works. [Results](../experiments/2026-12-28-set-facts/RESULTS.md) |
| Reading signals about open colors | Pack 1 predicts 2% to 7% of how colors flow later, worth about 0.05 points. Exploratory. |
| Rating empty deck slots below an average card | Drafts worse decks (section 9). |

### D. How much is left

An advisor that knew every pack in advance, and built the deck our models like best, gained +2.7 points on the deck models and +0.9 (0.4) on draw luck. That is a ceiling, because nobody can see future packs. Our guess is that about 1 point at most can still be reached. This was exploratory, and the models are least reliable for decks unlike the ones people play.
