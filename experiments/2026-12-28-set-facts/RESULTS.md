# Drafting by a set's own facts: results (runs 52388754246 and 52394813086, 2026-12-28)

**Verdict: NOT SETTLED by the registered rule. Nothing is ported.** It is nowhere near "works": of the four readings
that had to pass against the shipped advisor, one does. All checks passed, after NEO replaced SNC (the protocol's
amendment).

Points of game win rate (SE), by the set's own results on the half the advisor didn't learn from:

| set | set-facts less | facts grader | names grader |
|---|---|---|---|
| LTR | shipped | +0.691 (0.114) | **-1.210 (0.162)** |
| LTR | general | +0.489 (0.105) | -0.848 (0.146) |
| NEO | shipped | +0.097 (0.119) | **-0.754 (0.155)** |
| NEO | general | -0.308 (0.122) | -0.758 (0.156) |
| EOE | shipped | +0.053 (0.089) | -0.185 (0.112) |
| EOE | general | -0.219 (0.077) | -0.220 (0.098) |

The rule asked for 0.30 against shipped in LTR and NEO, and 0.15 against general on their mean, on both graders. The
means against general are +0.091 (0.080) and -0.803 (0.107). "Drop it" needed both graders to rule out a gain in LTR,
and there the facts grader sees one.

## What it says

- **Predicting decks better didn't mean drafting better ones.** The refit predicts held-out results better than judge C
  in LTR (+7.9 of 1e-4 log loss a game) and NEO (+6.1), hardly in EOE (+0.5). Yet only LTR shows any gain, and only on
  the grader with the arm's own form.
- **The graders disagree most where the arm changes most.** In LTR it drafts 10.9 creatures a deck instead of 7.5, and
  cards of lower average win rate. Drafters' decks with more creatures win more there. The names grader, which knows
  which cards and colors those are, rates these decks lower. That fits facts standing for particular good cards or
  colors, but this run doesn't show which.

## Not registered, looked at afterwards

- **general** gains on the facts grader (+0.20, +0.41 and +0.27) and not on the names grader (-0.36, 0.00 and +0.04).
  So the names grader doesn't back putting judge C in the deck score's place either.
- **The fit isn't stable.** NEO's two halves, each with its own fit, read -0.44 (0.20) and +0.60 (0.14) on the facts
  grader. The SEs don't include how much a refit would change the advisor, so they are too small.
- Every card in the simulated decks was found in the dump's names, accents included.

## Limits

- The names grader failed its power check in SNC, so it isn't reliable everywhere. In these three sets it sees the
  known-bad advisor by 7 SEs or more. Neither grader is an experiment: drafters chose their decks.
- SNC's readings of set-facts and general were never looked at.

Full tables: `reports/report.md`.
