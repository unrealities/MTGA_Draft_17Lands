"""Build this experiment's heads from a copy of the app (a2b353d: main at 4.38
without the composition multipliers, #320).

    python heads.py SRC_PARENT OUT_PARENT HEAD

Each edit must match exactly once.
"""

import os
import shutil
import sys

ENGINE, VALUE = "engine.py", "deck_value.py"
CURVE = (VALUE, "        builds.append((build_variant_curve(full, pair, metrics, tier_data), pair, ()))\n", "")
SCORE = "            score_build(deck, colors, len(full), metrics, splash, tier_data)[0]\n"
AS_C = [
    (VALUE, SCORE, "            c_value.points(\n"
                   "                deck, score_build(deck, colors, len(full), metrics, splash, tier_data)[0], metrics\n"
                   "            )\n"),
    (VALUE, "from src.advisor.deck_scorer import identify_top_pairs\n",
     "from src.advisor.deck_scorer import identify_top_pairs\nimport c_value\n"),
]
WEIGHT = "    DECK_VALUE_WEIGHT = 1.0\n"
FINAL = "                final_score = (base_score + power_bonus) * cast_mult\n"

HEADS = {
    # The deck score, without the 24-spell curve build: the C heads' control.
    "no-curve": [CURVE],
    # Judge C in place of the deck score.
    "c-value": [CURVE, *AS_C],
    # The same, with value to the deck counting twice as much.
    "c-value-2": [CURVE, *AS_C, (ENGINE, WEIGHT, "    DECK_VALUE_WEIGHT = 2.0\n")],
    # Known worse (power check): the card's overall win rate and nothing else.
    "gihwr-only": [
        (ENGINE, FINAL, FINAL + "                final_score = raw_gihwr\n"),
        (ENGINE, WEIGHT, "    DECK_VALUE_WEIGHT = 0.0\n"),
    ],
}


def edit(texts, head):
    """{file: text} with the head's edits made."""
    texts = dict(texts)
    for name, old, new in HEADS[head]:
        n = texts[name].count(old)
        if n != 1:
            raise SystemExit(f"{head}: {old!r} matches {n} times in {name}")
        texts[name] = texts[name].replace(old, new)
    return texts


def read(parent):
    out = {}
    for name in (ENGINE, VALUE):
        with open(os.path.join(parent, "src", "advisor", name), encoding="utf-8") as f:
            out[name] = f.read()
    return out


def build(src_parent, out_parent, head):
    shutil.copytree(os.path.join(src_parent, "src"), os.path.join(out_parent, "src"))
    for name, text in edit(read(src_parent), head).items():
        with open(os.path.join(out_parent, "src", "advisor", name), "w", encoding="utf-8") as f:
            f.write(text)


if __name__ == "__main__":
    build(*sys.argv[1:4])
