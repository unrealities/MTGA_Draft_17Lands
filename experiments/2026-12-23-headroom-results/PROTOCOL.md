# Do game results back drafting for judge C? (registered 2026-12-23)

## Question

Headroom A drafted 4,864 real drafts' packs with judge C in the deck score's
place. C rates the resulting decks 0.71 points of game win rate above the
current advisor's, D 0.19 above, and the deck score 0.68 below
(`../2026-12-23-headroom-c-picks/RESULTS.md`). Those are three opinions about
simulated decks. What do real games say such decks are worth?

## Why not compare drafters' picks

The first plan was to ask whether drafters won more when their pick matched C's
rather than the current advisor's. A pilot dropped it before anything about C was
computed. On 23,380 TMT drafts (`pilot/`), it compared the known-bad gihwr-only
advisor with the advisor without value to the deck, in points of game win rate
for each pick where they differ:

| controls | reading (SE) |
|---|---|
| none | -0.13 (0.08) |
| player's record, games played, rank | -0.37 (0.08) |
| those, and how the drafter made their other picks | -0.46 (0.08) |

C's effect would be about 0.07 a pick (0.7 points over ten or so changed picks).
The controls alone move the reading by three to five times that, so what they
miss could easily be as large as the effect. More drafts wouldn't help.

## Method

The method of the TDM and SNC outcome check (`../2026-12-20-judge-disagreement/`).

- **Fresh decks:** every 40-card deck in a set's game dump from a draft outside
  the judges' training sample. Sets with **20,000** or more are read and weigh the
  same; the rest are left out.
- **The change:** the facts of c-value-2's deck less the base's, for the same
  packs, over headroom A's 256 drafts a set. c-value-2 is the head A chose.
- **The reading:** game results of the fresh decks are fit within each set, with
  play or draw and the player's record, games played and rank as controls. The
  fitted slopes times the change give points of game win rate. No slope of the
  judges' is used. SEs are clustered by draft and include the spread of the
  change over drafts.

Two readings:

1. **On the facts:** the fit is on all the deck facts the judges read.
2. **On the judges:** the fit is on three numbers, the deck score and the log-odds
   of C and D. The results choose how much of each to believe. D bends where C is
   straight, so if creatures or removal stop paying at the numbers C drafts, this
   reading falls towards D's.

The first shares C's straight-line form, so agreement there is partly expected.
The second is the harder test.

## Checks (R0: if one fails, no reading is shown)

- All 19 sets.
- C's own reading of the change, over all sets, is within 0.10 of headroom A's
  +0.707.
- With results dealt at random between decks, 20 times a set, both readings
  average zero and spread as their SEs say (each within 3 of its own SEs).
- gihwr-only, known worse, reads below zero by 3 SEs on both readings.

## Verdict (fixed now), on c-value-2

- **Supported:** both readings are 0.30 or more, with 95% lower bounds above 0.
  It is **weak** if either wouldn't survive a hidden lean as large as the one the
  player controls remove. Supported leads to designing a port, with its own
  registration. Weak support leads to no port by itself.
- **Not worth it:** both 95% upper bounds are under 0.30. Work on the deck score
  for drafting stops.
- **Not settled:** anything else. No port. If the first reading passes and the
  second doesn't, C overstates the gain.

0.30 is headroom A's own line. c-value, gihwr-only, the slopes and the single sets
are descriptive.

## Known before registering

- Headroom A's and B's results, Phase 1's bake-off, and the TDM and SNC outcome
  check, which used these sets' fresh decks for another switch and sided with C.
- C beats the deck score on held-out sets, so slopes like C's are expected.
- Headroom B used up to 240,000 decks a set, many of them among these, to ask
  other questions.
- A smoke run on HOB with results dealt at random. HOB has 6,705 fresh decks, so
  it will be left out.

## Limits

- Drafters weren't assigned their decks. The controls catch only part of that.
- The slopes describe drafters' decks. An advisor's average deck can sit where
  few drafters' do, and the games of one deck can't show what follows if everyone
  drafts that way.
- It judges the finished decks of a ceiling head, not a version that could ship.

## Files

`changes.py`, `results_fit.py`, `results_report.py`, `tests/`, `workflow.yml`
(copied to `.github/workflows/headroom-results.yml`), and `pilot/`, the pick
pilot's scripts as they were run.

## Amendment, 2026-12-23, before any reading

Run 51418925556 failed before it fit anything, so no result has been seen. The
question, the checks and the verdict are unchanged. What changed:

- The workflow didn't install `numba`, which the app imports. 17 jobs restarted
  crashing workers until the time limit. It is installed now, and each job first
  checks that the app loads.
- KTK and TMT have no fresh decks: all their drafts are in the judges' training
  sample. The scripts crashed on that. They now report such a set with 0 decks.
  It is left out like any set under 20,000, and still counts in the checks on the
  19 sets and on C's own reading, with points taken at an even win rate.
- The time limit for a set is 90 minutes instead of 180.

Run 51454701585 then stopped in SNC and DMU, again before any reading was looked
at. `changes.py` demands decks from both advisors in 98% of the drafts, and it
counted drafts headroom A never simulated because they have too few recorded
picks (9 in SNC, 6 in DMU, the same ones under every head). A left them out too.
The 98% now covers the simulated drafts, which must be the same in every head.
All 19 sets run again from one commit.
