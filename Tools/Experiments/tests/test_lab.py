"""The kit on the app itself, with the MKM dataset the app's tests use."""

import copy
import json
import os

import pytest

import compare
import judges
import lab
from conftest import ROOT

DATASET = os.path.join(ROOT, "tests", "data", "MKM_PremierDraft_Data_2024_5_3.json")
EXPERIMENT = '''
from experiment import Arm, Experiment, Rule, Variant

def worst_build(app, pool):
    return min(app.builds(pool), key=lambda b: b["rating"])["deck_cards"]

EXPERIMENT = Experiment(arms=(Arm("shipped"), Arm("worst", deck=Variant(call=worst_build))), rules=(Rule("C", at_least=0.1),), units={"MKM": 2})
'''


@pytest.fixture(scope="module")
def app():
    return lab.App(DATASET)


@pytest.fixture(scope="module")
def names(app):
    """Rated nonland cards' names, as a dump gives them."""
    cards = app.dataset.get_card_ratings().values()
    return sorted({c["name"].split(" // ")[0] for c in cards if app.gihwr(c) and "Land" not in c["types"]})


def draft(names, picks=15):
    """Three rounds of packs; the drafter takes each pack's first card."""
    rows, pool = [], []
    for r in range(3):
        for p in range(picks):
            pack = [names[(37 * (r * picks + p) + 11 * i) % len(names)] for i in range(6)]
            rows.append([r + 1, p + 1, pack[0], pack, sorted(pool)])
            pool.append(pack[0])
    return {"id": "d1", "skill": 0.6, "games": 100, "wins": 3, "losses": 3, "picks": rows}


def test_build_grade_and_report(tmp_path, names):
    path = lambda n: str(tmp_path / n)
    with open(DATASET, encoding="utf-8") as f:
        data = json.load(f)
    lab.write(path("a.gz"), data)
    next(iter(data["card_ratings"].values()))["deck_colors"]["All Decks"]["gihwr"] = 52.0
    lab.write(path("b.gz"), data)
    (tmp_path / "e.py").write_text(EXPERIMENT)
    units = [{"id": f"d{k}", "pool": {n: 1 for n in names[k::5][:45]}} for k in (1, 2)]
    lab.write(path("units.gz"), units)
    ratings = ["--ratings", path("a.gz"), path("b.gz")]
    common = ["build", "--src", ROOT, "--experiment", path("e.py"), "--units", path("units.gz"), "--set", "MKM", *ratings]
    lab.main([*common, "--out", path("all.gz")])
    for arm in ("shipped", "worst"):
        lab.main([*common, "--arms", arm, "--out", path(f"{arm}.gz")])
    lab.main(["grade", "--src", ROOT, "--built", path("all.gz"), *ratings, "--cast", "--out", path("g1.gz")])
    lab.main(["grade", "--src", ROOT, "--built", path("shipped.gz"), path("worst.gz"), *ratings, "--cast", "--out", path("g2.gz")])
    # Arms built apart give what arms built together give.
    assert compare.main(["same", path("g1.gz"), path("g2.gz"), "--least", "4"]) == 0
    assert compare.main(["report", "--experiment", path("e.py"), path("g1.gz"), "--json", path("rep.json")]) == 0
    rep = json.loads((tmp_path / "rep.json").read_text())
    assert rep["worst"]["changed"]["MKM"] > 0 > rep["worst"]["measures"]["MKM"]["deck score"][0]
    assert not rep["worst"]["passes"]
    with pytest.raises(SystemExit, match="two of the builds"):
        lab.main(["grade", "--src", ROOT, "--built", path("all.gz"), path("worst.gz"), *ratings, "--out", path("x.gz")])


def early_and_late(path, names, day=1):
    """early.py's two files: "Early" is the better of two cards on day 1, "Late" of the games after."""
    with open(DATASET, encoding="utf-8") as f:
        data = json.load(f)
    for part, rates in (("early", (70.0, 40.0)), ("late", (40.0, 70.0))):
        for card in data["card_ratings"].values():
            if card["name"] in names:
                for stats in card["deck_colors"].values():
                    stats["gihwr"] = rates[names.index(card["name"])]
        data["meta"] = {**data.get("meta", {}), "early.py": {
            "part": part, "day": day, "start": "2026-01-02", "run": "example", "excluded": ["d0", "d5", "d7"],
        }}
        lab.write(path(f"{part}{day}.gz"), data)
    return [path(f"early{day}.gz"), path(f"late{day}.gz")]


def test_early_ratings_build_and_late_ones_grade_whatever_the_draft(tmp_path, app):
    path = lambda n: str(tmp_path / n)
    white = sorted({c["name"] for c in app.dataset.get_card_ratings().values()
                    if c["colors"] == ["W"] and app.gihwr(c) and "Land" not in c["types"] and "//" not in c["name"]})
    two, rest = white[:2], white[2:24]
    ratings = early_and_late(path, two)
    (tmp_path / "e.py").write_text(EXPERIMENT)
    ids = ("d0", "d5")
    assert {lab.half(i) for i in ids} == {1, 2}  # on halves, each would be built on another file
    lab.write(path("units.gz"), [{"id": i, "pool": {n: 1 for n in two + rest}} for i in (*ids, "outside:1")])

    def build(files, out, *options):
        lab.main(["build", "--src", ROOT, "--experiment", path("e.py"), "--units", path("units.gz"), "--set", "MKM",
                  "--arms", "shipped", "--ratings", *files, "--out", path(out), *options])

    def grade(files, built="b.gz"):
        lab.main(["grade", "--src", ROOT, "--built", path(built), "--ratings", *files, "--out", path("g.gz")])

    with pytest.raises(SystemExit, match="did not exclude draft outside"):
        build(ratings, "x.gz")
    build(ratings, "b.gz", "--limit", "2")
    built = lab.read(path("b.gz"))
    assert built["order"] == lab.EARLY_LATE
    decks = [built["units"][i]["shipped"] for i in ids]
    assert decks[0] == decks[1] and two[0] in decks[0]["cards"] and two[1] not in decks[0]["cards"]

    grade(ratings)
    late = lab.App(ratings[1])
    expected = judges.DeckScore(late.scorer).win([judges.deck_facts(late.reader, decks[0]["cards"], 24)])[0]
    got = lab.read(path("g.gz"))["units"]
    assert [got[i]["shipped"]["grades"]["deck score"] for i in ids] == pytest.approx([expected] * 2, abs=1e-4)

    # Swapped, from two days, one of them unlabeled: refused. So is a build that lost its order.
    with open(DATASET, encoding="utf-8") as f:
        lab.write(path("plain.gz"), json.load(f))
    other = early_and_late(path, two, day=2)
    for files in (ratings[::-1], [ratings[0], other[1]], [ratings[0], path("plain.gz")]):
        with pytest.raises(SystemExit, match="one early.py run"):
            build(files, "x.gz")
    lab.write(path("outside.gz"), {**built, "units": {"outside:1": built["units"]["d0"]}})
    with pytest.raises(SystemExit, match="did not exclude draft outside"):
        grade(ratings, "outside.gz")
    del built["order"]
    lab.write(path("old.gz"), built)
    with pytest.raises(SystemExit, match="build them again"):
        grade(ratings, "old.gz")


def test_early_ratings_from_before_exclusions_were_recorded_need_rebuilding(tmp_path):
    paths = [tmp_path / "early.gz", tmp_path / "late.gz"]
    for path, part in zip(paths, ("early", "late")):
        lab.write(path, {"meta": {"early.py": {"part": part, "day": 1, "start": "2026-01-02"}}})
    with pytest.raises(SystemExit, match="rerun early.py"):
        lab.rating_order(paths)


def test_the_shipped_draft_is_the_replay_harness_own(app, names):
    """Baseline parity: no variant, no difference from replay.py --simulate."""
    import simulate
    from collections import Counter
    from experiment import Arm

    d = draft(names)
    sim = simulate.simulate_draft(app, d, Counter())
    got = lab.build_unit(app, d, [Arm("shipped")], "drafts", Counter())["shipped"]
    assert got["cards"] == lab.named([{"name": c[0], "count": c[1]} if isinstance(c, list) else c for c in sim["cards"]])
    assert sum(got["pool"].values()) == sim["pool_size"] == 45


def test_arms_do_not_see_each_others_remembered_values(app, names):
    """Suggest Deck remembers a pool's decks by its cards alone, whatever the settings."""
    from collections import Counter
    from experiment import Arm, Variant

    def suggested(app, pool):
        decks = app.deck_builder.suggest_deck(pool, app.metrics, None)
        return next(iter(decks.values()))["deck_cards"]

    upside_down = {k: -v for k, v in app.scorer.WEIGHTS.items()}
    a = Arm("a", deck=Variant(call=suggested))
    b = Arm("b", deck=Variant(call=suggested, settings={"src.advisor.deck_scorer.WEIGHTS": upside_down}))
    unit = {"id": "d1", "pool": {n: 1 for n in names[::7][:45]}}
    run = lambda arms: lab.build_unit(app, unit, arms, "pools", Counter())
    together = run([a, b])
    assert together == {**run([b]), **run([a])}
    assert together["a"]["cards"] != together["b"]["cards"]


def test_forget_drops_the_advisors_last_pick(app):
    app.DraftAdvisor._deck_value_memo = (app.metrics, "a pick", {"Bear": 1.0})
    lab.forget(app)
    assert app.DraftAdvisor._deck_value_memo == (None, None, None)


def test_drafts_are_shared_by_arms_with_one_draft_variant(app, names, monkeypatch):
    from collections import Counter
    from experiment import Arm, Variant

    calls = []
    real = lab.simulate.draft_pool
    monkeypatch.setattr(lab.simulate, "draft_pool", lambda *a: calls.append(1) or real(*a))
    first = Variant(call=lambda app, pack, pool, r, p: {c["name"]: -i for i, c in enumerate(pack)})
    arms = [Arm("a", draft=first), Arm("b", draft=first, deck=Variant(call=lambda app, pool: app.builds(pool)[-1]["deck_cards"]))]
    got = lab.build_unit(app, draft(names), arms, "drafts", Counter())
    assert calls == [1] and got["a"]["pool"] == got["b"]["pool"]


def test_dump_names_with_lost_letters_find_their_card():
    names = lab.DumpNames({"Bespoke Bō": "Bespoke Bō", "Bat": "Bat // Man", "Cat": "Cat", "Cot": "Cot"})
    assert names.get("Bespoke B?", "-") == "Bespoke Bō" and names.get("Bat", "-") == "Bat // Man"
    assert names.get("C?t", "-") == "-"


def test_facts_count_colors_pips_and_sources(app, names):
    deck = app.build(app.cards(names[::7][:45]))
    f = judges.deck_facts(app.reader, lab.named(deck), 45)
    assert f["lands"] + sum(f[f"cmc{i}"] for i in range(1, 7)) == 40
    assert f["basics"] + f["nonbasics"] == f["lands"] and f["n_colors"] >= 1
    for name in ("C", "C+"):
        assert set(judges.Judge(name).columns) <= set(f) and 30 < judges.Judge(name).win([f])[0] < 75


def test_missing_spells_are_charged_by_the_pools_own_size(app, names):
    deck = app.build(app.cards(names[::7][:45]))
    short = copy.deepcopy(deck)
    spells = [c for c in short if "Land" not in c["types"]]
    for c in spells[:6]:
        short.remove(c)
    score = lambda size: judges.deck_facts(app.reader, lab.named(short), size)["score"]
    assert score(28) > score(45) == score(42)


def test_custom_builders_cannot_change_the_input_pool_or_later_arms(app, names):
    from collections import Counter
    from experiment import Arm, Variant

    def trim(app, pool):
        pool[0]["types"].append("changed")
        pool.pop()
        return pool

    def keep(app, pool):
        return pool

    unit = {"id": "p", "pool": {n: 1 for n in names[:3]}}
    cards = app.cards(names[:3])
    before = copy.deepcopy(cards)
    arms = [Arm("trim", deck=Variant(call=trim)), Arm("keep", deck=Variant(call=keep))]
    got = lab.build_unit(app, unit, arms, "pools", Counter())
    assert got["trim"]["pool"] == got["keep"]["cards"] == lab.named(before)
    assert app.cards(names[:3]) == before


def test_custom_drafter_cannot_change_cards_for_later_picks(app, names):
    from experiment import Variant

    def pick(app, pack, pool, r, p):
        pack[0]["types"].clear()
        pool[0]["types"].clear()
        return {pack[0]["name"]: 1}

    cards = app.cards(names[:2])
    before = copy.deepcopy(cards)
    lab.Drafter(app, Variant(call=pick)).advise(cards[:1], cards[1:], 1, 2)
    assert cards == before


def test_judge_hashes_record_model_contents(app):
    c = judges.Judge("C")
    score = judges.DeckScore(app.scorer)
    orig = lab.judge_hashes([score, c])
    assert set(orig) == {"deck score", "C"}
    c.spec["c0"] += 1
    assert lab.judge_hashes([score, c])["C"] != orig["C"]
    with pytest.raises(SystemExit, match="duplicate"):
        lab.judge_hashes([c, judges.Judge("C")])


def test_one_ratings_file_cannot_supply_both_halves(tmp_path):
    a, b = str(tmp_path / "a.gz"), str(tmp_path / "b.gz")
    lab.write(a, {"same": True})
    lab.write(b, {"same": True})
    with pytest.raises(SystemExit, match="distinct"):
        lab.rating_hashes([a, b])


def test_example_leaves_out_an_empty_build_list(app, monkeypatch):
    from example import best_by_c_plus

    monkeypatch.setattr(app, "builds", lambda pool: [])
    assert not best_by_c_plus(app, [])
