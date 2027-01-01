# Advisor replay

Measures a change to the draft advisor on real drafts. It replays picks from
17Lands' public Premier Draft data through two copies of the app (a pull
request and its base) and compares them on the same drafts.

It is separate from the app: nothing in `src/` imports it, and the app's tests
don't run it. CI runs the harness's own tests on every pull request, so a change
to the app that breaks the harness fails there.

## What it reports

- **Picks:** how often the card the drafter took was the advisor's first
  choice (top-1) or among its first three (top-3), for all drafters and for
  strong ones (60%+ game win rate over 50+ games). Picking by highest GIH WR is
  shown as a yardstick.
- **Event wins:** in finished events, how event wins relate to
  - *regret*: how far the drafter's picks fell below the advisor's top choice,
    in standard deviations of the pack's scores. If an advisor knows better
    picks, drafters who stray from it should win less, so more negative is
    better;
  - *rank regret*: how many cards the advisor ranked above the drafter's pick
    (0 when they took its top card). More negative is better;
  - *missed top*: the share of picks that weren't the advisor's top card. More
    negative is better;
  - *deck score*: the app's score for the best quick build of the final pool.
    More positive is better. Pool GIH WR is shown as a yardstick.

  In 4.35 the report pairs picks by set, draft, pack and pick number. A pick
  contributes only when both advisors scored it. Rank counts distinct card
  names in the replay's recommendation order, with tied scores retaining that
  order. The win slopes use completed events with pool scores from both runs.
  A dash marks a slope or comparison the data cannot estimate, for example
  when every drafter has the same missed-top rate.

  Each slope is per +1 SD of its measure and controls for set, games played, and the drafter's
  historical game win rate. Skill is grouped in four-percentage-point buckets
  starting at 30%, with 74% and above in the top bucket. The report computes
  those boundaries in whole percentage points.

  Read the three pick measures together. Regret in SDs reads how the advisor spaces
  its scores within a pack as well as the order it puts the cards in: two
  advisors that order every pack the same can differ on it. Rank regret and
  missed top read only the order. A learned pick model once read 4.2 SEs worse
  than main on regret but no worse on rank regret (0.5 SEs better) or missed top
  (1.9 SEs better), and giving its order main's score gaps took the whole
  regret difference away. A change in regret alone can reflect different score
  spacing. Rank regret and missed top help check whether ordering changed too.
- **Head minus base** for each, with a paired bootstrap standard error. Treat a
  difference smaller than about two SEs as no difference.

Card ratings come from the whole format, including the replayed drafts, so the
numbers compare advisors with each other; they aren't out-of-sample accuracy.
The `holdout` option also replays on ratings without the replayed drafts' games.

Since 4.33, replay pools preserve the order cards were picked, reconstructed
from successive pool snapshots. Older reports used card-column order, which
changed lane detection while recent picks counted more (through 4.41);
lane-sensitive results from then are approximate to that extent.

The deck-score measure is the best score among the builds Suggest Deck ranks
(`draft_builds()` in `src/advisor/builds.py`). Copies of the app from before 4.41
don't have that function, so the harness lists the builds Suggest Deck has ranked
since 4.33.
Reports up to 4.41 scored a splash as a third main color and a soup of four or
five colors as three, and also tried the curve build, which drafts no longer
use. Their deck scores aren't comparable with newer ones. Copies from before
December 2026 are still scored that way, without the curve build, so theirs can
be several points off what that version's Suggest Deck showed. Suggest Deck
also leaves out decks with fewer than 15 spells; this measure doesn't.

## On GitHub

The **Advisor replay** workflow runs on pull requests that change
`src/advisor/` or this folder, comparing the pull request with its base. It
replays 100 drafts per set, and the report is on the run's summary page. The
count is low so that a slow advisor still finishes in the hour each set's job
gets: at 0.4 seconds a pick, which is what weighing each card's value to the
deck costs, the run takes about 35 minutes. A failed or timed-out set fails
the report. Each set must have at least one pick scored by both advisors.

To run it by hand: Actions → Advisor replay → Run workflow. Pick the branch to
test, and set:

- `base`: the branch, tag or commit to compare with (default `main`);
- `sets`: a JSON list of set codes, for example `["FRA", "TDM"]`; empty means
  all ten;
- `drafts`: drafts per set (default 100). Each set's job stops after 60
  minutes (180 with `holdout` or `simulate`). Start with fewer drafts when
  combining both options.
- `salt`: any text, to sample different drafts. Use a new salt to confirm a
  result on drafts it wasn't tuned on;
- `holdout`: also replay on ratings rebuilt from the set's game data, once with
  the replayed drafts' games in them and once without. Rebuilding changes the
  ratings in its own right, so the leak is the difference between those two;
- `simulate`: also let each advisor draft the packs itself and report the
  deck win rate it reaches (see below). It takes several times longer.

## Simulated drafts

Replaying the drafter's picks shows how often an advisor agrees with them, not
what the advisor would end up with. With `--simulate`, `simulate.py` also has
each advisor draft the same packs itself. It takes its own top card at every
pick. From pick 9 the packs that come back around reflect its choices: where
it took A and the drafter took H, the returning pack holds H in place of A
(if another drafter took A, the pack stays as it was). Other drafters are
assumed to pick as they did. Then Suggest Deck builds the pool, and the deck score of
its first deck becomes an expected game win rate. The report adds that win
rate per set, head minus base.

Only whole drafts are simulated. The dumps hold some drafts with no rows at
all for one of the three packs, and those are left out; a draft that only
lacks a few picks' rows still counts when its pools show what was taken.

Each advisor builds with its own Suggest Deck, but one deck score grades both
decks: the base's, with the base's win-rate constants. The head replays first,
and the base's replay takes `--judge` with the head's results. So a head that
only changes the deck score's calibration reads zero here, and a head that
changes the deck score itself is judged by the old one. A grade uses only the
deck's cards and the pool's size: the base reads each deck's colors from its
cards, its own decks and the head's alike, so a head that changes how Suggest
Deck reports a deck's colors reads zero too. With `holdout`, the rebuilt and
held-out sections get this table too.

The deck score both builds the deck and grades it. A change that alters how
the advisor values cards relative to the deck score can therefore look better
or worse here for that reason alone. Read this section as a screen next to the
pick and event-win tables, not as a verdict on its own.

## Locally

```sh
SET=FRA
curl -fsSLo dump.csv.gz "https://data.17landscapes.com/analysis_data/draft_data/draft_data_public.$SET.PremierDraft.csv.gz"
curl -fsSLo dataset.json.gz "https://unrealities.github.io/MTGA_Draft_17Lands/${SET}_PremierDraft_All_Data.json.gz"
git worktree add ../base main

poetry run python Tools/AdvisorReplay/sample.py --dump dump.csv.gz --drafts 300 --out drafts.json.gz
poetry run python Tools/AdvisorReplay/replay.py --src . --drafts drafts.json.gz --dataset dataset.json.gz --set $SET --label head --out results/$SET.head.json
poetry run python Tools/AdvisorReplay/replay.py --src ../base --drafts drafts.json.gz --dataset dataset.json.gz --set $SET --label base --out results/$SET.base.json
poetry run python Tools/AdvisorReplay/report.py results/*.json
```

For simulated drafts, add `--simulate` to both replays and
`--judge results/$SET.head.json` to the base's.

For a holdout comparison, download the game dump and rebuild ratings twice.

```sh
curl -fsSLo games.csv.gz "https://data.17landscapes.com/analysis_data/game_data/game_data_public.$SET.PremierDraft.csv.gz"
poetry run python Tools/AdvisorReplay/holdout.py --games games.csv.gz --drafts drafts.json.gz --dataset dataset.json.gz --rebuilt rebuilt.json.gz --heldout heldout.json.gz
```

Run both replays and the report for each dataset, using separate output
directories for the two pairs. Compare the rebuilt and held-out runs to
measure the effect of including the sampled drafts' games. The rebuild counts
card copies for game-in-hand and games-not-seen rates, and excludes tutored
copies from games-not-seen counts. The dataset template can store game counts
in `samples` or the older `gih` field. A published overall win rate without a
usable count stops the rebuild so the original rate cannot leak into it.

For an experiment that builds every deck on early ratings and grades it on
later games, use [the experiment kit](../Experiments/README.md). Its matched
files exclude the sampled drafts from both periods.

Sampling reads the whole dump (about a minute); replaying 300 drafts through
one copy of the advisor takes about 20 seconds.

## Files

| file | does |
|---|---|
| `sample.py` | Picks drafts from a dump by a hash of their ID, so a sample is repeatable. Standard library only. |
| `replay.py` | Runs one copy of the app (`--src`) over the sampled drafts: the advisor at every pick, the deck score on the final pool. |
| `simulate.py` | Lets the advisor draft a draft's packs itself, with wheel swaps, and scores Suggest Deck's deck (`replay.py --simulate`). |
| `holdout.py` | Rebuilds the dataset's win rates from a game dump, with and without the sampled drafts. Standard library only. |
| `report.py` | Pairs the base and head results by draft and writes the Markdown report. Needs only NumPy. |
| `lanes.py` | Compares lane rules with the colors drafters played, preserving pick order and checking parity with the app. |
| `lanes_report.py` | Summarizes lane agreement by pool size, with draft-level bootstrap uncertainty. |
| `tests/` | Tests for the replay and lane scripts: `poetry run pytest Tools/AdvisorReplay/tests`. |

`replay.py` uses only the app's public entry points: `DraftAdvisor`,
`SetMetrics`, `Dataset` and the quick deck builders in `src.card_logic`. If one
of those changes, `replay.py` needs to change with it.


## Lane accuracy

Actions → **Lane accuracy** → **Run workflow** runs the separate lane study
manually; it does not run automatically on pull requests. Inputs are `sets`
(a JSON list, empty for the replay's ten sets), `drafts` (3000 per set by
default), and `salt` (changes the sampled drafts). Each set downloads draft
and game data plus the app dataset. The report appears in the run summary
and the `lanes-report` artifact.

For local use, first sample drafts as above and download the matching game
data, then run:

```sh
poetry run python Tools/AdvisorReplay/lanes.py --src . --drafts drafts.json.gz --games games.csv.gz --dataset dataset.json.gz --set FRA --out results/FRA.lanes.json
poetry run python Tools/AdvisorReplay/lanes_report.py results/*.lanes.json
```

The tool compares the app with recency, no-switch and most-cards variants.
The study below also had column-order and neither, from when the app still
counted recent picks more. Agreement is with the drafter's played colors,
which need not be the best colors; it does not measure a benefit from
following the lane. See the [protocol and results](../../experiments/2026-11-15-lane-accuracy/RESULTS.md)
and the [joint-removal replay](../../experiments/2026-11-15-joint-removals/RESULTS.md).
