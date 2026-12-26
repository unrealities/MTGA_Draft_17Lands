# Experiments

Compares changes to the draft advisor or the deck builder on the same drafts or
the same pools, with one set of graders, checks and statistics. An experiment is
one short file: the arms and the rule. Nothing in `src/` imports this folder.

Use [Advisor replay](../AdvisorReplay/README.md) to see how a branch's picks
compare with drafters' picks and wins. Use this to ask whether a change makes
better **decks**, and for changes you don't want to make a branch for.

## An experiment

```python
from experiment import Arm, Experiment, Rule, Variant

EXPERIMENT = Experiment(
    on="drafts",                      # or "pools"
    units={"SNC": 500, "TDM": 500},   # how many of each set
    arms=(
        Arm("shipped"),               # the first arm is the base
        Arm("half value", draft=Variant(settings={
            "src.advisor.engine.DraftAdvisor.DECK_VALUE_WEIGHT": 0.5})),
    ),
    rules=(Rule("C", at_least=0.25, ses=3),),
)
```

- **`on="drafts"`**: each arm drafts the packs itself, then builds its deck.
- **`on="pools"`**: every arm builds from the same real pool. Much faster, and
  the right one for a change to deck building alone.
- **A `Variant`** changes the app's `settings` while it runs, or replaces a step
  with `call`. A draft policy is `call(app, pack, pool, pack_no, pick_no)` and
  returns `{card name: score}`. A deck builder is `call(app, pool)` and returns
  the deck's cards. `app.advise`, `app.build` and `app.builds` (every deck
  Suggest Deck makes, shown or not) are the app's own steps to build on.
- **A `Rule`** is one part of the pass rule, on an arm minus the base. Write it,
  and the sample sizes, before the run. Each part must hold in every set, or with
  `each_set=False` on the mean of the sets.

[example.py](example.py) is a full one.

## Running it

The example requires both sets. From the repository root, run the following
commands with Poetry installed. Keep the input dumps for repeat runs.

```sh
set -e
cd Tools/Experiments
export PYTHONHASHSEED=0
for SET in SNC TDM
do
    N=40000
    if [ "$SET" = TDM ]
    then
        N=10000
    fi
    mkdir -p "$SET"
    curl -fsSLo "$SET/games.csv.gz" "https://data.17landscapes.com/analysis_data/game_data/game_data_public.$SET.PremierDraft.csv.gz"
    curl -fsSLo "$SET/dataset.json.gz" "https://unrealities.github.io/MTGA_Draft_17Lands/${SET}_PremierDraft_All_Data.json.gz"
    poetry run python ratings.py --games "$SET/games.csv.gz" --dataset "$SET/dataset.json.gz" --out "$SET/a.json.gz" "$SET/b.json.gz"
    poetry run python pools.py --games "$SET/games.csv.gz" --n "$N" --salt example-1 --out "$SET/pools.json.gz"
    poetry run python lab.py build --src ../.. --experiment example.py --units "$SET/pools.json.gz" --ratings "$SET/a.json.gz" "$SET/b.json.gz" --set "$SET" --out "$SET/built.json.gz"
    poetry run python lab.py grade --src ../.. --built "$SET/built.json.gz" --ratings "$SET/a.json.gz" "$SET/b.json.gz" --cast --out "graded/$SET.json.gz"
done
poetry run python compare.py report --experiment example.py graded/SNC.json.gz graded/TDM.json.gz
```

For a set used to train C and C+, `pools.py` estimates which drafts to exclude
from the current dump. Updates to the public dump can change that selection.
For a held-out evaluation, give `--training-games` the original training
dump for that set. Use `--used` to exclude any pools you inspected earlier.

For `on="drafts"`, sample with `AdvisorReplay/sample.py` in place of `pools.py`.

- **Another version of the app:** build each arm with its own `--src` and
  `--arms`, then give every built file to one `grade`.
- **Shards:** split the units, build and grade each part, and give `report` every
  file.
- **Time:** about 0.05 seconds a pool. A draft takes 10 to 20 seconds on GitHub's
  runners for each draft variant, because the advisor prices every card's value to
  the deck. Arms that share a draft variant object share its drafts.

## Early in a set

Whole-format ratings say nothing about a set's first days, when most cards have no
win rate yet. For an experiment on those, build the two ratings with `early.py` in
place of `ratings.py`:

```sh
poetry run python early.py --games games.csv.gz --picks draft.csv.gz --dataset dataset.json.gz \
    --units units.json.gz --day 2 --out early.json.gz late.json.gz
```

- Give `lab.py` the two files in that order, to `build` and to `grade`. Each file says
  which one it is, so every unit is built on the games of the set's first `--day` days
  and graded on the games after day 14. A swapped or mixed pair is refused.
- Give `early.py --units` the full sample before splitting it into shards. Both files
  record the excluded draft IDs and a shared hash of the pair. `lab.py` accepts a
  subset of those drafts, including a shard or a `--limit` run. It rejects any draft
  missing from the exclusions and files from different runs, even for the same day.
- If your early and late files only record the dates and part, rerun `early.py` with
  the full sample, then rebuild and grade the decks. Ordinary halves from
  `ratings.py` still work as before.
- As 17Lands does, a card is rated once it has 500 copies in hand. Average picks
  come from the same days of the draft dump as the file's games.
- The dumps of TLA and TMT have no rows for first picks, so average picks read a
  little late there. That moves the estimated win rates of unrated cards.
- The public dumps hold about half the games 17Lands itself has. A live first day
  falls between a dump's days 1 and 2.
- All units of a set share one draw of early ratings, so more units don't average
  that noise out. Compare across many sets, with errors from the spread between
  them; the standard errors in `report` are too small here.

## What it takes care of

Each of these can turn a result around:

- **Luck in the ratings.** Decks are built on one half of the drafts' ratings and
  graded on the other. On one set of ratings, the deck picked as best is also the
  one whose cards were luckiest in it.
- **Short pools.** Missing spells are charged against the pool's own size, as
  Suggest Deck does. Charging against a full pool once turned a reading of −0.15
  points into +0.31.
- **Remembered values.** The advisor and Suggest Deck keep their last results by
  cards alone. They are cleared between arms, so one arm never gets another's.
- **One grader.** Every deck is graded from its cards alone, by one copy of the
  app, whichever arm or version built it.

## Checks

`report` shows no reading unless every set and unit is there once, at most 5% of
units were left out, every deck has 40 cards from its pool and a grade from every
judge, and each set uses the same two rating halves throughout. Pool experiments
require identical pools across arms. The grader records the app scorer and judge
file hashes so a different model with the same name cannot slip into a report.

`compare.py same` checks all sampled IDs and arms. Pass `--arms shipped` to
restrict the check to a saved baseline. When comparing graded runs, the grade
names and finite values must match within 0.0001. The report writes JSON
`null` for estimates or standard errors with too few observations.

Use the regression check in both cases below.

1. two builds with different `PYTHONHASHSEED`s;
2. the base arm against a saved run, after any change to this folder.

## Reading a report

- A unit where both arms have the same deck counts as zero, unless the rule says
  `changed=True`.
- Standard errors are over units within a set. Sets count equally in the mean.
- The **judges** estimate game win rate from a deck's cards. They learned from
  drafters' decks, so a gain is an estimate, not games won. `deck score` is the
  app's own score, which leans toward the app's own picks; C and C+ lean toward
  decks like those they would pick. Don't count a judge that also picked the deck.
- **cast_t3** and **color_screw_t3** come from the app's mana simulator, for units
  where the arms' decks differ.
- `--judges` also takes a judge's file, including LightGBM ones if `lightgbm` is
  installed.

## Files

| file | does |
|---|---|
| `experiment.py` | `Variant`, `Arm`, `Rule`, `Experiment`. |
| `lab.py` | Builds every arm's decks, then grades them. |
| `judges.py`, `judges/` | Deck facts, and the judges that read them. |
| `compare.py` | Checks, paired statistics, the rule, the report, and `same`. |
| `pools.py` | Samples real pools from a game dump. Standard library only. |
| `ratings.py` | Splits a set's ratings into two independent halves. |
| `early.py` | A set's ratings as they stood after its first days, and later games' ratings to grade with. |
| `tests/` | `poetry run pytest Tools/Experiments/tests`. |
