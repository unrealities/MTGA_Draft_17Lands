import json
from dataclasses import replace

import pytest

import compare
from experiment import Arm, Experiment, Rule

E = Experiment(arms=(Arm("base"), Arm("new")), rules=(Rule("C", at_least=0.4, ses=3),), units={"AAA": 20, "BBB": 20})


def deck(win, card="X", **more):
    return {"cards": {card: 40}, "pool": {"X": 45, "Y": 45}, "grades": {"C": win, **more}}


def graded(s, n=20, first=0, gain=1.0, changed=2, **over):
    """n units; every changed-th has another deck, gain +- 0.1 better."""
    units = {}
    for i in range(first, first + n):
        new = deck(55.0) if i % changed else deck(55.0 + gain + (0.1 if i % 4 else -0.1), "Y")
        units[f"{s}{i}"] = {"base": deck(55.0), "new": new}
    return {"set": s, "sampled": n, "left_out": {}, "ratings": ["a", "b"], "judges": ["C"], "units": units, **over}


def test_an_unchanged_deck_counts_as_zero_unless_only_changed_decks_count():
    units = graded("AAA")["units"]
    assert compare.mean(compare.differences(units, "new", "base", "C"))[0] == pytest.approx(0.5, abs=0.06)
    changed = compare.differences(units, "new", "base", "C", changed=True)
    assert len(changed) == 10 and min(changed) > 0.8


def test_sets_weigh_equally_whatever_their_size():
    m, se, n = compare.over_sets([(1.0, 0.3, 10), (3.0, 0.4, 1000)])
    assert m == 2.0 and se == pytest.approx(0.25) and n == 1010


@pytest.mark.parametrize("rule, reading, ok", [
    (Rule("C", at_least=0.25, ses=3), (0.25, 0.08, 9), True), (Rule("C", at_least=0.25), (0.24, 0.01, 9), False),
    (Rule("C", ses=3), (0.25, 0.09, 9), False), (Rule("C", ses=3), (-1.0, 0.01, 9), False),
    (Rule("C", below=2), (1.78, 0.058, 9), True), (Rule("C", below=2), (1.95, 0.058, 9), False),
    (Rule("C", above=-2), (-1.9, 0.1, 9), False), (Rule("C", at_least=0), (float("nan"), float("nan"), 0), False)])
def test_rules(rule, reading, ok):
    assert compare.holds(rule, reading) is ok


def test_report_joins_shards_and_reads_the_rule():
    text = []
    files = [graded("AAA", 10), graded("AAA", 10, first=10), graded("BBB")]
    rep = compare.report(files, E, text.append)
    assert rep["new"]["passes"] and set(rep["new"]["measures"]) == {"AAA", "BBB", "mean of sets"}
    assert "**passes**" in "\n".join(text)
    json.dumps(rep)


def test_builds_on_halves_and_on_early_ratings_do_not_mix():
    text = []
    files = [graded("AAA", order="halves"), graded("BBB", order="early, then late")]
    assert not compare.report(files, E, text.append) and "early ratings" in "\n".join(text)


def test_one_set_below_the_rule_fails_unless_the_mean_decides():
    files = [graded("AAA"), graded("BBB", gain=0.7)]
    assert not compare.report(files, E, lambda t: None)["new"]["passes"]
    mean = Experiment(arms=E.arms, rules=E.rules, units=E.units, each_set=False)
    assert compare.report(files, mean, lambda t: None)["new"]["passes"]


def broken(**over):
    d = graded("BBB")
    d["units"]["BBB0"]["new"].update(over)
    return d


@pytest.mark.parametrize("second, why", [
    (graded("BBB", 19), "19 units sampled"), (graded("AAA", first=5), "in two files"), (graded("CCC"), "expected"),
    (graded("BBB", 18, sampled=20, left_out={"no deck": 2}), "left out"), (graded("BBB", judges=["D"]), "different judges"),
    (graded("BBB", 18, sampled=20), "units read"), (broken(cards={"X": 39}), "39 cards"),
    (broken(cards={"Z": 40}), "aren't in the pool"), (broken(grades={}), "no C"),
    (broken(grades={"C": float("nan")}), "no C"), (broken(grades={"C": None}), "no C"),
    (broken(grades=None), "no C"), (broken(grades={"C": 55, "cast_t3": float("nan")}), "no cast_t3")])
def test_a_failed_check_shows_no_reading(second, why):
    text = []
    assert compare.report([graded("AAA"), second], E, text.append) is None
    assert why in "\n".join(text) and "points (SE)" not in "\n".join(text)


def test_a_rule_on_casting_needs_it_only_where_decks_differ():
    e = Experiment(arms=E.arms, rules=(Rule("cast_t3", above=-2, changed=True),), units={"AAA": 20})
    d = graded("AAA")
    assert compare.report([d], e, lambda t: None) is None
    for u in d["units"].values():
        if u["base"]["cards"] != u["new"]["cards"]:
            for x in u.values():
                x["grades"]["cast_t3"] = 80.0 + x["grades"]["C"] / 10
    assert compare.report([d], e, lambda t: None)["new"]["passes"]


def test_only_pool_experiments_require_the_same_pool_for_all_arms():
    files = [graded("AAA"), broken(pool={"X": 44, "Y": 46})]
    assert "different pools" in "\n".join(compare.gather(files, E)[1])
    assert not compare.gather(files, replace(E, on="drafts"))[1]


def test_optional_measure_missing_on_one_arm_is_omitted_from_the_table():
    files = [graded(s) for s in E.units]
    for f in files:
        for decks in f["units"].values():
            decks["base"]["grades"]["cast_t3"] = 80.0
    rep = compare.report(files, E, lambda t: None)
    assert set(rep["new"]["measures"]["AAA"]) == {"C"}


def test_judge_hashes_must_match_across_shards_and_sets():
    files = [graded("AAA", 10), graded("AAA", 10, first=10), graded("BBB")]
    for f in files:
        f["judge_hashes"] = {"C": "v1"}
    assert not compare.gather(files, E)[1]
    for f in files[1:]:
        f["judge_hashes"] = {"C": "v2"}
        assert "different judges" in "\n".join(compare.gather(files, E)[1])
        del f["judge_hashes"]
        assert compare.gather(files, E)[1]
        f["judge_hashes"] = {"C": "v1"}


def test_judge_hashes_must_identify_every_judge_if_present():
    files = [graded(s, judge_hashes={"D": "v1"}) for s in E.units]
    assert compare.gather(files, E)[1]
    assert compare.same(files[0], files[0])[1]


@pytest.mark.parametrize("changed, reading", [(99, [None, None, 0]), (20, [pytest.approx(0.9), None, 2])])
def test_json_uses_null_for_missing_estimates(tmp_path, monkeypatch, changed, reading):
    e = replace(E, rules=(Rule("C", above=0, changed=True),), each_set=False)
    files = {"AAA": graded("AAA", first=1, changed=changed), "BBB": graded("BBB", first=1, changed=changed)}
    monkeypatch.setattr(compare, "read", files.__getitem__)
    monkeypatch.setattr(compare.ex, "load", lambda path: e)
    path = tmp_path / "report.json"
    assert compare.main(["report", "--experiment", "test", "AAA", "BBB", "--json", str(path)]) == 0
    rep = json.loads(path.read_text())["new"]
    assert rep["rules"][0][1]["mean of sets"] == [reading, False]
    assert not rep["passes"]


def test_same_sees_a_changed_deck_and_a_changed_grade():
    a, b = graded("AAA"), graded("AAA")
    assert compare.same(a, b) == (40, [])
    b["units"]["AAA1"]["new"] = deck(55.0, "Y")
    b["units"]["AAA3"]["base"]["grades"]["C"] = 56.0
    assert len(compare.same(a, b)[1]) == 2
    assert compare.same(a, b, ["base"])[0] == 20


def test_same_checks_coverage_and_all_requested_arms():
    a, b = graded("AAA"), graded("AAA")
    del b["units"]["AAA1"]["new"]
    assert compare.same(a, b)[1] and compare.same(b, a)[1]
    assert compare.same(a, b, ["base"]) == (20, [])
    assert compare.same(a, b, ["new"])[1]
    assert compare.same(a, b, ["missing"])[1]
    del b["units"]["AAA1"]
    assert compare.same(a, b, ["base"])[1] and compare.same(b, a, ["base"])[1]


@pytest.mark.parametrize("grades", [None, {}, {"C": 55.0, "extra": 1}, {"C": float("nan")}, {"C": float("inf")}, {"C": None}])
def test_same_checks_every_grade_in_both_directions(grades):
    a, b = graded("AAA"), graded("AAA")
    b["units"]["AAA1"]["new"]["grades"] = grades
    assert compare.same(a, b)[1] and compare.same(b, a)[1]


def test_same_requires_grades_only_when_both_files_are_graded():
    a, b = graded("AAA"), graded("AAA")
    for decks in b["units"].values():
        for d in decks.values():
            del d["grades"]
    assert compare.same(a, b)[1]
    assert compare.same(b, b)[1]
    del b["judges"]
    assert compare.same(a, b) == (40, [])
    assert compare.same(b, b) == (40, [])


def test_same_checks_judge_hashes():
    a = graded("AAA", judge_hashes={"C": "v1"})
    assert compare.same(a, graded("AAA", judge_hashes={"C": "v2"}))[1]
    assert compare.same(a, graded("AAA"))[1]


def test_same_least_still_counts_only_compared_decks(monkeypatch):
    monkeypatch.setattr(compare, "read", lambda path: graded("AAA"))
    args = ["same", "one", "two", "--arms", "base", "--least"]
    assert compare.main([*args, "20"]) == 0
    assert compare.main([*args, "21"]) == 1
    assert compare.main(["same", "one", "two", "--arms", "base", "base", "--least", "21"]) == 1
