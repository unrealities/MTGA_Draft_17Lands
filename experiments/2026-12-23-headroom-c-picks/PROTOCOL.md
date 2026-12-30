# Headroom A: how much better could the advisor draft with a better deck score? (registered 2026-12-23)

## Why

Value to the deck (#294) scores a card by how much it raises the deck score of
the pool's best quick build. It gained about 0.8 points. The deck score sees
about three quarters of the deck signal that judge C, a linear regression on
deck facts, sees on held-out sets (23.4 against 30.7, Phase 1). C's extra terms
gave no practical gain when they only ranked Suggest Deck's finished decks. They
have never been used to choose picks.

This run puts C itself in the deck score's place and asks how much C then says
the decks gain. **C grades its own choices, so the reading is optimistic: a
ceiling for this way of using a better deck score, not a gain to ship.** A
small reading closes the question. A large one only earns a check against game
results.

## Heads

The app is `a2b353d`: main at 4.38 without the composition multipliers (#320),
which would push for some of the same things as C.

| head | value to the deck measures a build by | role |
|---|---|---|
| base | the deck score | baseline |
| no-curve | the deck score, without the 24-spell "curve" build | control for the C heads |
| c-value | judge C, without the curve build | ceiling |
| c-value-2 | the same, at weight 2 instead of 1 | ceiling, pushed harder |
| gihwr-only | win rate alone, value to the deck off | known worse, power check |

The curve build is dropped because C's count terms favor 24 spells over 23, and
Suggest Deck never makes such a deck. C reads the advisor's own ratings (half A)
through `c_value.py`; the frozen judge isn't refit.

## Data

- 19 sets. The drafts and rating halves are those of the composition run
  (51207799580). That run used each set's first 1,000 drafts; this one uses the
  next **256**.
- The advisor and Suggest Deck use half A, and every judge grades on half B.
- `sim_replay.py` also saves the deck C would choose among Suggest Deck's decks
  for the same pool, so the ceiling is read two ways: **picks** (Suggest Deck
  chooses the deck, as now) and **picks and deck** (C chooses it too).

## Checks (R0: if one fails, no reading is shown)

- 19 sets, 256 drafts each, the same drafts and scored picks in every head.
- Each head's job repeats base on 5 drafts, which must match the base job.
- At most 2% of a set's simulated decks are left ungraded for any head.
- **Power:** gihwr-only reads worse than base by 3 SEs on the deck score judge
  and on C.

Rank regret is reported, not a check: at this size it would miss a known-worse
head about half the time.

## Verdict (fixed now)

From the better of the two C heads, by its picks reading on C, minus base, equal
weight for each set:

- **Little headroom:** both the picks and the picks-and-deck readings are under
  **0.10** points. Work on the deck score for drafting stops.
- **Headroom:** the picks reading is **0.30** or more, and D's 95% upper bound
  for the same picks isn't below 0. The next step is a check against real game
  results, with its own registration. Nothing is ported from this run.
- **In between:** anything else. No port, and not a priority.

SEs should be about 0.02, so the lines are far apart. Taking the better of two
heads adds a little optimism, which suits a ceiling.

The deck score judge, C+, D, each head against no-curve, the deck facts and the
sets are descriptive. So is no-curve against base: if it looks harmless, it
joins the next simplification run, where it is tested by that run's rules.

## Known before registering

- Phase 1's bake-off, the 2B and pool-size re-readings, and the #294 and
  composition results.
- A smoke run of 2 TMT drafts a head (drafts 2,991 and 2,992, not used here).
  Its readings weren't looked at. In it, `c_value.py` matched the grader's C on
  28 of 28 decks.

## Limits

- It is the ceiling of this plug-in: one-card-ahead picks, the quick builds and
  the advisor's other rules. Planning ahead or synergy could add more.
- C's terms are associations in drafters' own decks. An advisor that drafts for
  them can overdo them, as the land term did, and C wouldn't see it. D shares
  C's facts and data, so it is only a partial check.

## Files

`c_value.py`, `heads.py`, `sim_replay.py`, `headroom_report.py`, `tests/`,
`workflow.yml` (copied to `.github/workflows/headroom-c-picks.yml`).
