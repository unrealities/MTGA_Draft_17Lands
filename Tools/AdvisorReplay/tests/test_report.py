import json

import numpy as np
import pytest

import report


def runs(n=400, seed=0):
    """Base and head replays where head's picks match the drafter more often.

    Drafters who stray from head (higher regret) win fewer games; base's
    regret is noise.
    """
    rng = np.random.default_rng(seed)
    out = {"base": {"FRA": {}}, "head": {"FRA": {}}}
    for i in range(n):
        follow = rng.random()
        wins = int(round(6 * follow))
        common = {
            "id": f"d{i}",
            "skill": 0.62,
            "games": 100,
            "wins": wins,
            "losses": 3,
            "pool_gihwr": 55.0 + follow,
        }
        out["base"]["FRA"][f"d{i}"] = common | {
            "picks": [[1, 1, 1, rng.random(), 0], [2, 5, 0, rng.random(), 1]],
            "deck_score": rng.random(),
        }
        out["head"]["FRA"][f"d{i}"] = common | {
            "picks": [[1, 1, 0, 1 - follow, 0], [2, 5, 0, 1 - follow, 1]],
            "deck_score": follow,
        }
    return out


def test_pick_table():
    table = report.pick_table(runs())
    assert "| base | 50.0 / 100.0 |" in table
    assert "| head | 100.0 / 100.0 |" in table
    assert "| highest GIH WR | 50.0 / 100.0 |" in table
    assert "**+50.0 points** (paired bootstrap SE 0.0)" in table


def test_wins_table_finds_the_better_advisor():
    lines = report.wins_table(runs()).splitlines()
    regret = next(line for line in lines if line.startswith("| regret"))
    deck = next(line for line in lines if line.startswith("| final pool"))
    _, _, base, head, diff, _, _ = regret.split("|")
    assert float(head) < -1 and abs(float(base)) < 0.3
    assert float(diff.split("**")[1]) < 0
    _, _, base, head, diff, _, _ = deck.split("|")
    assert float(head) > 1 and float(diff.split("**")[1]) > 0


def test_wins_table_reads_rank_and_missed_top():
    out = runs()
    rng = np.random.default_rng(1)
    # Drafters who stray from head take cards it ranks lower, and miss its top
    # card; base's ranks are noise.
    for d in out["head"]["FRA"].values():
        stray = d["picks"][0][3]
        d["picks"] = [[1, 1, int(3 * stray), stray, 0], [2, 5, int(stray > 0.5), stray, 1]]
    for d in out["base"]["FRA"].values():
        d["picks"] = [[*p[:2], int(rng.integers(0, 3)), *p[3:]] for p in d["picks"]]
    lines = report.wins_table(out).splitlines()
    for start in ("| rank regret", "| missed top"):
        line = next(line for line in lines if line.startswith(start))
        _, _, base, head, diff, _, _ = line.split("|")
        assert float(head) < -1 and abs(float(base)) < 0.3
        assert float(diff.split("**")[1]) < -1


def test_needs_enough_complete_events():
    assert report.wins_table(runs(n=50)).startswith("Fewer than 100")


def test_constant_nonzero_rank_has_no_event_win_slope():
    data = runs(n=100)
    table = report.wins_table(data)
    for label in ("rank regret", "missed top"):
        row = next(line for line in table.splitlines() if line.startswith(f"| {label}"))
        assert row.split("|")[2:5] == [" – ", " – ", " – "]


def test_incomplete_head_pool_score_is_excluded():
    data = runs(n=100)
    data["head"]["FRA"]["d0"]["deck_score"] = None
    assert report.wins_table(data).startswith("Fewer than 100")


def test_win_slope_uses_only_variation_within_the_controls():
    group = np.repeat([0.0, 1.0], 4)
    ctrl = np.column_stack([np.ones(len(group)), group])
    x = 10 * group + np.tile([0, 1, 2, 3], 2)
    wins = 1 + 2 * x - 15 * group
    np.testing.assert_allclose(report.wins_slope(x, wins, ctrl), 2 * x.std())
    assert np.isnan(report.wins_slope(group, wins, ctrl))


def test_report_rejects_missing_comparison(tmp_path, capsys):
    path = tmp_path / "FRA.head.json"
    path.write_text(json.dumps({
        "set": "FRA", "label": "head", "drafts": list(runs(n=3)["head"]["FRA"].values())
    }))
    with pytest.raises(SystemExit) as exc:
        report.main([str(path)])
    assert exc.value.code != 0
    assert "shared by base and head" in capsys.readouterr().err


def test_empty_set_cannot_disappear_from_an_otherwise_valid_report(tmp_path):
    for label, sets in runs(n=3).items():
        for code, drafts in [("FRA", list(sets["FRA"].values())), ("DFT", [])]:
            (tmp_path / f"{code}.{label}.json").write_text(json.dumps({
                "set": code, "label": label, "drafts": drafts
            }))
    with pytest.raises(SystemExit) as exc:
        report.main(list(map(str, tmp_path.iterdir())))
    assert exc.value.code != 0


def test_load_pairs_drafts(tmp_path):
    data = runs(n=5)
    del data["head"]["FRA"]["d0"]
    data["base"]["FRA"]["d1"]["picks"].pop(0)
    data["head"]["FRA"]["d2"]["picks"] = []
    for label in report.LABELS:
        drafts = list(data[label]["FRA"].values())
        (tmp_path / f"{label}.json").write_text(
            json.dumps({"set": "FRA", "label": label, "drafts": drafts})
        )
    loaded = report.load(sorted(map(str, tmp_path.iterdir())))
    assert (
        list(loaded["base"]["FRA"])
        == list(loaded["head"]["FRA"])
        == ["d1", "d2", "d3", "d4"]
    )
    for label in report.LABELS:
        assert [p[:2] for p in loaded[label]["FRA"]["d1"]["picks"]] == [[2, 5]]
        assert loaded[label]["FRA"]["d2"]["picks"] == []
    assert report.report(loaded).startswith("## Picks")


def test_pick_table_without_shared_picks():
    data = runs(n=1)
    for label in report.LABELS:
        data[label]["FRA"]["d0"]["picks"] = []
    assert "No picks scored by both" in report.pick_table(data)


def test_sim_table_only_with_simulated_drafts():
    data = runs()
    assert report.sim_table(data) is None
    assert "Simulated drafts" not in report.report(data)
    rng = np.random.default_rng(1)
    for i, draft in data["base"]["FRA"].items():
        win = 55 + rng.normal()
        draft["sim"] = {"win": win}
        data["head"]["FRA"][i]["sim"] = {"win": win + 0.5}
    table = report.sim_table(data)
    assert "| FRA | 400 |" in table
    assert "+0.500 (0.000)" in table
    assert "Simulated drafts" in report.report(data)
    assert "own deck score grades its deck" in report.report(data)

    # Where the base graded the head's decks, its grade is the one compared.
    for draft in data["base"]["FRA"].values():
        draft["sim"]["head_win"] = draft["sim"]["win"] + 0.2
    assert "+0.200 (0.000)" in report.sim_table(data)
    assert "The base's deck score grades both" in report.report(data)
