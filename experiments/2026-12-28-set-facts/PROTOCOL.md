# Drafting by a set's own facts (registered 2026-12-28)

## Question

Value to the deck rates a pool's quick builds by the deck score. Judge C, a linear fit on deck facts from 19 sets,
predicts wins better. Refit to one set's own games it predicts them better still, most of all in LTR (+9.2 of 1e-4
log loss a game, with lands, against +4.9 on average;
[card pairs](https://github.com/JamesYouL2/MTGA_Draft_17Lands/blob/exp/headroom-card-pairs/experiments/2026-12-23-headroom-card-pairs/RESULTS.md)).
That is about predicting finished decks. **Does the advisor draft better decks when the deck is rated by the set's own
fit?**

## Arms

The app is main at 12fe15e. Only what rates the quick builds changes.

| arm | a build is rated by | role |
|---|---|---|
| shipped | the deck score | base |
| general | judge C as frozen | is it the set, or just a better score? |
| **set-facts** | judge C's 34 facts, refit on this set's games | the question |
| gihwr-only | nothing: picks by overall win rate alone | known worse, power check |

Main colors and card names also predict wins, but no arm drafts by them. They are used to grade instead.

## Sets

- **LTR**: the largest gain, so the best chance. If it fails here, it can be dropped.
- **SNC**: the second largest on these facts among the sets with 100,000 decks, to confirm.
- **EOE**: about the smallest (+2.4), for comparison. The gain should be smaller here.

## Data

- 1,000 drafts a set (salt `setfacts1`). Their drafters' own decks are left out of every fit.
- Each set's games are split in halves by draft. A draft is played by an advisor with the ratings **and the fit** of
  its own half. Its deck is graded by slopes from the **other** half's results. So luck in the results that taught the
  advisor can't also reward it.
- A drafter's deck gets its facts from the ratings of the half it isn't in.

## Graders

Both are fit on the set's own results, with the player's record, games played, rank and play or draw as controls.
Readings are points of game win rate; SEs are clustered by draft and include the spread over the simulated drafts.

- **facts**: every deck fact, lands included. It has the same form as the arm, so agreement is partly expected.
- **names**: those, the deck's two main colors and the copies of each card. The harder test: if the facts only stand
  for certain good cards or colors, this grader credits those instead.

The deck score, C and C+ are reported too. They don't decide.

## Checks (R0: if one fails, no reading is shown)

- All three sets, with at least 97% of the drafts read.
- With results dealt at random between decks, both graders read zero on average and spread as their SEs say.
- gihwr-only reads worse than shipped by 3 SEs, in every set, on both graders.

## Verdict (fixed now)

- **Works:** set-facts beats shipped by **0.30** or more, with the 95% interval above 0, in LTR and in SNC, on both
  graders. And it beats general by **0.15** or more, interval above 0, on the mean of the two sets, on both graders.
  - **Weakly**, if any of the first four readings wouldn't survive a hidden lean as large as the one the player
    controls make, in either direction.
  - **Not for the reason given**, if set-facts beats general by as much in EOE as in LTR on both graders.
- **Drop it:** in LTR, on both graders, the 95% upper bound is under 0.30 against shipped, or under 0.15 against
  general.
- **Not settled:** anything else.

0.30 is the line of the headroom tests. Only "works" leads on, to designing a port with its own registration. Nothing
is ported from this run.

## Known before registering

- The headroom tests' results, by set. In them, general beat the deck score by +0.34 and +0.19 points in LTR and by
  +1.16 and +0.62 in SNC on real games, with SEs near 0.2 (fewer games, and value to the deck counted twice).
- The sets were chosen on their gains in these same games. That favors LTR a little in how well its fit predicts, but
  says nothing about picks.
- A smoke run of 20 drafts a set with results dealt at random, to check that everything works (run 52386701158,
  salt `smoke1`). It showed how the arms' decks differ on average, such as creature counts, but no real reading.
  Nothing in the plan was changed after it.

## Limits

- Drafters chose their decks. The controls catch only part of that.
- It needs a set's published games, so it can't help in a set's first weeks. Returning sets are the use.
- Judge C was fit on some of these games, both halves. With 34 slopes on over a million decks this favors general, if
  anything.
- Both sets' Traditional Draft games (about 55,000 decks each) are left untouched for a later check.

## Files

`arms.py`, `games_fit.py`, `set_read.py`, `set_report.py`, `tests/`, `workflow.yml` (copied to
`.github/workflows/set-facts.yml`). The drafting is `Tools/Experiments/lab.py`.

## Amendment, 2026-12-28, before any reading of set-facts or general was seen

Run 52388754246 failed R0, so its report showed no reading. Only the checks and gihwr-only's readings were then looked
at. LTR and EOE pass every check. SNC fails two:

- **The names grader can't see a bad advisor there.** gihwr-only less shipped reads +0.01 (0.28), against -1.78 (0.15)
  in LTR and -2.32 (0.33) in EOE. gihwr-only drafts 3.4 colors a deck in SNC. A likely reason is that a three-color set
  forgives this, but that wasn't tested. Whatever the reason, this grader can't confirm anything in SNC.
- 95.9% of its drafts are read, under 97%. The other 41 have picks missing from the dump, so no arm can draft them.

**NEO takes SNC's place.** It has the next largest gain from refitting the facts (+7.5, after LTR's +9.2 and SNC's
+7.9) and 134,000 decks. Its sample is drawn the same way (1,000 drafts, salt `setfacts1`). LTR and EOE aren't run
again. The checks, the bars and the verdict's rule stay as registered, with NEO for SNC. SNC's readings of set-facts and
general stay unread and count for nothing.

If NEO fails a check too, the experiment ends without a verdict. No other set is tried.
