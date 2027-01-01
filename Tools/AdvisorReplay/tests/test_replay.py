import gzip
import json
import os

import pytest

import replay

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
DATASET = os.path.join(ROOT, "tests", "data", "MKM_PremierDraft_Data_2024_5_3.json")


@pytest.fixture(scope="module")
def app():
    return replay.App(DATASET)


@pytest.fixture(scope="module")
def names(app):
    """Card names from the dataset, commons and uncommons first."""
    cards = app.dataset.get_card_ratings().values()
    return sorted(c["name"] for c in cards if c.get("rarity") in ("common", "uncommon"))


def draft(names, n_picks, pack_size=5):
    """A draft that takes the first card of each pack."""
    picks = []
    for i in range(n_picks):
        pack = names[i : i + pack_size]
        picks.append([1 + i // 14, 1 + i % 14, pack[0], pack, [p[2] for p in picks]])
    return {
        "id": "d1",
        "skill": 0.6,
        "games": 100,
        "wins": 7,
        "losses": 2,
        "picks": picks,
    }


def test_ranks_and_regret_of_each_pick(app, names):
    result = replay.replay_draft(app, draft(names, 3), replay.Counter())
    assert len(result["picks"]) == 3
    for pack, pick, rank, regret, gihwr_rank in result["picks"]:
        assert 0 <= rank < 5 and 0 <= gihwr_rank < 5
        assert regret >= 0 and (rank > 0 or regret == 0)
    # Too few cards for a deck.
    assert result["deck_score"] is None


def test_pool_is_in_pick_order():
    pool = replay.in_pick_order([], ["B"])
    pool = replay.in_pick_order(pool, ["A", "B"])
    # No row for the next pick: both new cards go after the known ones.
    assert replay.in_pick_order(pool, ["A", "A", "B", "C"]) == ["B", "A", "A", "C"]


def test_advisor_sees_the_pool_in_pick_order(app, names, monkeypatch):
    seen = []
    monkeypatch.setattr(
        app, "advise", lambda pack, pool, *a: seen.append([c["name"] for c in pool]) or {}
    )
    d = draft(names[::-1], 4)
    for pick in d["picks"]:
        pick[4] = sorted(pick[4])  # as the dump lists it
    replay.replay_draft(app, d, replay.Counter())
    assert seen[-1] == [p[2] for p in d["picks"][:3]]


def test_scores_a_full_pool(app, names):
    result = replay.replay_draft(app, draft(names, 30), replay.Counter())
    assert result["deck_score"] > 0
    assert 0 < result["pool_gihwr"] < 100


def card(name, color, gihwr, **fields):
    return {
        "name": name, "types": ["Creature"], "colors": [color], "cmc": 3,
        "mana_cost": f"{{2}}{{{color}}}", "count": 1, "tags": [],
        "deck_colors": {"All Decks": {"gihwr": gihwr}},
    } | fields


def splash_pool():
    """Forty cards of one color pair, a bomb of a third color and lands to cast it."""
    pool = [card(f"{color} {i}", color, 60.0) for color in "GR" for i in range(20)]
    vista = card(
        "Vista", "U", 55.0, types=["Land"], mana_cost="", cmc=0,
        text="{T}: Add {G} or {U}.", tags=["fixing_ramp"],
    )
    return pool + [card("Bomb", "U", 75.0), vista, vista]


def soup_pool():
    """Five good cards of every color, too few for a deck of two."""
    return [card(f"{color} {i}", color, 70.0) for color in "WUBRG" for i in range(5)] + [
        card(f"Weak {color} {i}", color, 40.0) for color in "WUBRG" for i in range(5)
    ]


@pytest.mark.parametrize("pool, colors", [(splash_pool(), 3), (soup_pool(), 5)])
def test_deck_score_is_the_first_suggested_decks(app, pool, colors):
    """The app's own score: a splash isn't a third main color, and a soup pays
    for every color it plays."""
    first = next(iter(app.suggest(pool).values()))
    spells = [c for c in first["deck_cards"] if c["types"] == ["Creature"]]
    assert len({c["colors"][0] for c in spells}) == colors
    assert app.deck_score(pool) == first["rating"]
    assert app.quick_build(pool)[1] == first["deck_cards"]


@pytest.mark.parametrize("pool", [splash_pool(), soup_pool()])
def test_older_copies_of_the_app_make_the_same_builds(app, pool, monkeypatch):
    """They have no draft_builds, so the harness lists the builds itself."""
    from src.advisor import builds

    expected = [(b.score, b.main) for b in app.draft_builds(pool, app.metrics)]
    monkeypatch.setattr(app.deck_builder, "score_build", builds.score_build, raising=False)
    assert app._older_builds(pool) == expected


def test_copies_without_score_build_still_get_a_score(app, monkeypatch):
    monkeypatch.setattr(app, "draft_builds", None)
    assert not hasattr(app.deck_builder, "score_build")
    assert app.quick_build(splash_pool())[0] > 0


def test_a_pool_without_cards_has_no_build(app):
    assert app.quick_build([]) == (0.0, [])


def test_skips_cards_missing_from_the_dataset(app, names):
    d = draft(names, 2)
    d["picks"][0][2] = "Not A Card"
    skipped = replay.Counter()
    assert len(replay.replay_draft(app, d, skipped)["picks"]) == 1
    assert skipped == {"taken card not in dataset": 1}


def test_command_line(tmp_path, names):
    drafts = tmp_path / "drafts.json.gz"
    with gzip.open(drafts, "wt") as f:
        json.dump([draft(names, 3)], f)
    out = tmp_path / "results" / "head.json"  # as in the workflow
    replay.main(
        [
            "--src",
            ROOT,
            "--drafts",
            str(drafts),
            "--dataset",
            DATASET,
            "--set",
            "MKM",
            "--label",
            "head",
            "--out",
            str(out),
        ]
    )
    result = json.loads(out.read_text())
    assert (result["set"], result["label"]) == ("MKM", "head")
    assert [d["id"] for d in result["drafts"]] == ["d1"]


def test_rank_and_regret():
    scores = {"a": 3.0, "b": 1.0, "c": 2.0}
    assert [replay.rank_of(scores, n) for n in "abc"] == [0, 2, 1]
    assert replay.regret(scores, "a") == 0
    assert replay.regret(scores, "b") == pytest.approx(2 / 0.8165, rel=1e-3)
