"""Example: of all the decks Suggest Deck builds, show the one judge C+ likes best.

This is the fresh-pool test of December 2026 (40,000 SNC and 10,000 TDM pools),
written for this kit. C+ picks the deck here, so its own reading is flattered and
the rule leans on C.
"""

from experiment import Arm, Experiment, Rule, Variant


def best_by_c_plus(app, pool):
    from judges import Judge

    builds = [b["deck_cards"] for b in app.builds(pool)]
    if not builds:
        return None
    wins = Judge("C+").win([app.facts(deck, len(pool)) for deck in builds])
    return builds[int(wins.argmax())]


EXPERIMENT = Experiment(
    on="pools",
    units={"SNC": 40000, "TDM": 10000},
    arms=(
        Arm("shipped"),
        Arm("bestC+", deck=Variant(call=best_by_c_plus)),
    ),
    rules=(
        Rule("C", at_least=0.25, ses=3),
        Rule("C+", at_least=0.25, ses=3),
        Rule("cast_t3", above=-2, changed=True),
        Rule("color_screw_t3", below=2, changed=True),
    ),
)
