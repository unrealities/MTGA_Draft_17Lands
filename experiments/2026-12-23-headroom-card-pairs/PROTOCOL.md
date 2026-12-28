# Headroom B: do specific cards, or pairs of cards, predict wins beyond judge C? (registered 2026-12-23)

## Why

The deck score and judge C describe a deck by the average quality of its cards
and a few counts. Neither knows which cards work together. If pairs of cards
said much more about results, synergy would be worth modeling. If they don't,
that idea can be dropped.

This is a regression on real game results. No drafts are simulated.

## Data

- 19 sets, up to **240,000** decks each from the 17Lands game dumps, by the same
  hash as Phase 1 (its 60,000 decks a set are the first of them).
- Every deck's facts use ratings from the half of the drafts it isn't in.
- The two rating halves are fit separately, so a test deck's games are never in
  a training deck's ratings.
- The drafts kept for advisor simulations are left out.

## Models

Each half of each set: 5 folds by draft, scored on the held-out fold. Penalties
are chosen on a fifth of the training drafts.

| model | what it knows |
|---|---|
| controls | on the play, the player's skill, experience and rank |
| C | + frozen judge C |
| facts | + C's facts and the land facts, refit in the set |
| colors | + the main colors |
| cards | + copies of each card in 200 or more decks (ridge) |
| pairs | + each pair of cards together in 200 or more decks (ridge) |
| boost | LightGBM on the facts and card counts, starting from C |

Cards and pairs are also fit on half the training drafts, to show whether their
gains are still growing with data.

**Planted synergy.** Results are redrawn from the card model with pair effects
added, worth 3 units over anything single cards can say: once spread over all
pairs (dense), once in 2% of them (sparse), once not at all. The same steps then
show how much of a known synergy they recover.

Gains are in units of 1e-4 log loss a game, equal weight for each set, with SEs
by draft. In Phase 1, C gained about 31 over the controls and the deck score
about 23. A spread of 1 win-rate point between decks is worth about 2 units.

## Checks (R0: if one fails, no reading is shown)

- All 19 sets, both halves.
- C beats the controls by 3 SEs.
- With no synergy planted, the pair model gains under 2 SEs or under 0.3.

## Verdict (fixed now)

The bar is **3** units, a tenth of what C knows. C's 7 over the deck score gave
no practical gain in choosing decks, so less than 3 isn't worth building.

**Synergy**, from pairs over cards and boost over cards:

- **Worth modeling:** either gains 3 or more and is above 0 by 1.96 SEs. Next
  would be a design with its own registration; nothing is ported from this run.
- **Little synergy:** pairs gain less than the worse-recovered planted synergy
  did (by 1.96 SEs), that one was itself recovered (by 1.96 SEs), and boost's
  95% upper bound is under 3. Synergy work stops.
- **Not usable from this data:** anything else. There may be synergy, but these
  games can't teach it. Synergy work stops too, unless a new source of
  information appears.

**Card names:** headroom if cards over C gain 3 or more and are above 0 by 1.96
SEs. Otherwise the ratings already carry what the names say.

The half-data rows, the other rows and the sets are descriptive.

## Known before registering

- Phase 1's bake-off, on 60,000 of these decks a set.
- A smoke run of the planted checks on one half of TMT (18,026 decks, 4,477
  pairs). Of about 3 units planted, it recovered none of the dense synergy and
  under a tenth of the sparse. That is why the run uses up to four times Phase
  1's decks and why the penalty grids were widened. No real reading was shown.
- A full smoke run on TMT, to check that the code works. Only its R0 rows were
  looked at (all passed; C gained 39 over the controls).

## Limits

- Synergy that exists but is spread thinly may be unrecoverable even here. The
  planted rows say how thinly.
- C was fit on Phase 1's decks, which are in this data. With 23 numbers fit on
  about a million decks, this can favor C only slightly.
- These are drafters' decks: a pair nobody plays can't be measured, and a pair's
  gain may belong to the kind of player who plays it.
- Only pairs and boosted trees are tried, not themes of many cards by name.

## Files

`pairs_fit.py`, `pairs_report.py`, `tests/`, `workflow.yml` (copied to
`.github/workflows/headroom-card-pairs.yml`).
