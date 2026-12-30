# Headroom B: results (run 51391734538, 2026-12-23)

**Card names: headroom. Synergy: not usable from this data, so synergy work
stops.** All R0 checks passed.

Gains on held-out drafts, 1e-4 log loss a game (SE). The bar was 3.

| step | gain |
|---|---|
| judge C over the player alone | +33.25 (0.24) |
| + C's facts and lands, refit in the set | +4.87 (0.11) |
| + main colors | +4.21 (0.09) |
| + card names | +4.17 (0.09) |
| **card names, over C (the three above)** | **+13.25 (0.17)** |
| **+ pairs of cards** | **+2.24 (0.06)** |
| LightGBM, over card names | -1.77 (0.12) |

## Card names

The registered reading, 13.25, is 40% of what C itself knows, and every set is
above 5. Only a third of it is the names. A third is weighing C's facts for the
set, and a third is which colors the deck plays.

## Synergy

- Pairs add 2.24, under the bar of 3. LightGBM adds nothing over card names.
- The pair gain is real: with nothing planted, the same steps found +0.01 (0.03).
- It isn't "little synergy" either. The steps recovered almost none of the 3
  units planted (dense -0.10, sparse +0.07), so what is really there must be
  larger or more concentrated than what was planted.
- It was still growing with data: 1.39 from half the drafts, 2.24 from all.
- It is uneven. BLB (6.3), DMU (5.7), FIN (4.0), DSK (3.4) and SOS (3.2) are over
  3, the other 14 sets under. The rule was the average, so this is a lead only.

## Limits

- These are associations in drafters' decks. Names and colors can also stand for
  the kind of player, beyond the skill, experience and rank controls.
- It needs a set's own game dump, up to 240,000 decks of it. An advisor would
  need that data before it could use any of this.
- Better prediction of finished decks isn't yet better picks.

Full tables: `reports/report.md`.
