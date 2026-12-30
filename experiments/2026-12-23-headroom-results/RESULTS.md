# Do game results back drafting for judge C? Results (run 51455350641, 2026-12-23)

**Verdict: NOT SETTLED. No port.** The first reading passes and the second
misses its line, so by the protocol C overstates the gain. All R0 checks passed.

c-value-2's decks less the base's, in points of game win rate (SE), over 15 sets,
1.32 million fresh decks and 6.5 million games:

| C says | D says | results, on the facts | results, on the judges |
|---|---|---|---|
| +0.70 | +0.13 | +0.446 (0.053) | +0.295 (0.047) |

- **How it missed:** the second reading had to be 0.30 or more and is 0.295. That
  is a miss by far less than its error. The rule is kept as registered.
- **Size:** game results put the gain at about 40 to 65% of what C claimed. When
  they weigh the three judges together, D gets a slope of 0.83 (0.02), C 0.29
  (0.02), and the deck score about zero, -0.002 (0.001).
- **It leans on the player controls:** without them the readings are +0.190
  (0.059) and +0.027 (0.051). Controls raise the reading here, so weaker players
  tend to have the decks C likes. The script's test for weak support looks only
  for controls that lower it, so it would not have flagged this. A hidden lean of
  the same size (0.26) the other way would take away most of the gain.

Not registered, looked at afterwards:

- **Sets disagree far more than chance** (chi-squared 71 and 78 on 14 df). On the
  judges, 7 of 15 sets read 0.30 or more (DSK +1.14, BLB +0.71, DFT +0.69, SNC
  +0.62) and 5 read below zero. The SEs above are for these 15 sets. For sets in
  general they would be about 0.12 and 0.10.
- D's opinion of a set tracks its reading better than C's (correlation 0.83
  against 0.64). The second reading is partly built from D, so some of that is
  automatic; on the facts it is 0.71 against 0.55.

Limits are in the protocol. The main one is that drafters chose their own decks.

HOB and MSH had under 20,000 fresh decks, KTK and TMT none. Two earlier starts
(51418925556 and 51454701585) failed on setup before any reading was looked at;
the protocol's amendment lists the fixes. Full tables: `reports/report.md`.
