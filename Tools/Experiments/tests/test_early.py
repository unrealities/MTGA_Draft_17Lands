import gzip
import json
from datetime import date
from pathlib import Path

import pytest

import early
import lab

GAMES = "expansion,draft_id,draft_time,game_time,build_index,main_colors,won,opening_hand_Bear,drawn_Bear,tutored_Bear,deck_Bear"
PICKS = "expansion,draft_id,draft_time,pack_number,pick_number,pick,pack_card_Bear"
DAYS = (("2026-01-01", 3, "True"), ("2026-01-02", 1100, "True"), ("2026-01-05", 600, "False"),
        ("2026-01-15", 700, "False"), ("2026-01-16", 800, "True"))


def games(timed=True):
    lines = [GAMES if timed else GAMES.replace("game_time,", "")]
    for day, n, won in DAYS:
        when = f"{day} 01:00:00" + (f",{day} 02:00:00" if timed else "")
        lines += [f"X,d{i % 50},{when},0,WU,{won},1,0,0,1" for i in range(n)]
    return [line + "\n" for line in lines]


def picks():
    rows = [("a", "2026-01-02", 0, "Bear"), ("b", "2026-01-03", 4, "Bear"), ("d0", "2026-01-02", 9, "Bear"),
            ("a", "2026-01-02", 1, '"Bear, the Second"'), ("c", "2026-02-20", 13, "Bear")]
    return [PICKS + "\n"] + [f"X,{who},{day} 01:00:00,0,{n},{name},1\n" for who, day, n, name in rows]


def dataset():
    stats = lambda: {"All Decks": {"gihwr": 1.0, "ata": 7.0, "samples": 9}, "WU": {"gihwr": 1.0, "samples": 9}}
    return {"card_ratings": {"1": {"name": "Bear // Cub", "deck_colors": stats()},
                             "2": {"name": "Nobody's Pick", "deck_colors": stats()}}}


def write(path, text):
    with gzip.open(path, "wt") as f:
        f.write(text)
    return str(path)


def run(tmp_path, day, data=None, unit_ids=("d0",)):
    out = [str(tmp_path / "early"), str(tmp_path / "late")]
    early.main(["--games", write(tmp_path / "g", "".join(games())), "--picks", write(tmp_path / "p", "".join(picks())),
                "--dataset", write(tmp_path / "d", json.dumps(data or dataset())),
                "--units", write(tmp_path / "u", json.dumps([{"id": i} for i in unit_ids])),
                "--day", str(day), "--out", *out])
    return [early.read(p)["card_ratings"] for p in out]


@pytest.mark.parametrize("timed", (True, False))
def test_day_one_is_the_first_busy_day(timed):
    assert early.first_day(games(timed)) == date(2026, 1, 2)
    with pytest.raises(SystemExit):
        early.first_day(games(timed)[:500])


@pytest.mark.parametrize("day,rate,copies", ((1, 100.0, 1078), (4, 64.71, 1666), (14, 45.83, 2352)))
def test_early_and_late_ratings_share_no_game_nor_the_units(tmp_path, day, rate, copies):
    first, late = run(tmp_path, day)
    stats = first["1"]["deck_colors"]
    assert stats["WU"]["samples"] == stats["All Decks"]["samples"]
    assert stats["All Decks"]["samples"] == copies and stats["All Decks"]["gihwr"] == rate
    # 784 later games, all won. Whether the card is rated goes by all 3,136 games.
    assert late["1"]["deck_colors"]["All Decks"]["samples"] == 3136
    assert late["1"]["deck_colors"]["All Decks"]["gihwr"] == 100.0


def test_an_older_dataset_gets_the_dumps_rates_too(tmp_path):
    """The bundled MKM dataset counts games under "gih". No card keeps its own rate."""
    path = Path(__file__).parents[3] / "tests" / "data" / "MKM_PremierDraft_Data_2024_5_3.json"
    data = json.loads(path.read_text(encoding="utf-8"))
    (eye,) = [c for c in data["card_ratings"].values() if c["name"] == "Private Eye"]
    assert eye["deck_colors"]["All Decks"]["gihwr"] == 58.75
    eye["name"] = "Bear"  # the one card in the games above
    for made, rate in zip(run(tmp_path, 4, data), (64.71, 100.0)):
        rated = {c["name"]: c["deck_colors"]["All Decks"]["gihwr"] for c in made.values()
                 if c["deck_colors"]["All Decks"]["gihwr"]}
        assert rated == {"Bear": rate}


def test_average_picks_are_those_days_picks(tmp_path):
    ata = lambda d: [c["deck_colors"]["All Decks"]["ata"] for c in d.values()]
    # Pick 1 on day 1, pick 5 on day 2; February's pick 14 is late. The unit's own pick never counts.
    for day, first in ((1, 1.0), (2, 3.0)):
        early_file, late_file = run(tmp_path, day)
        assert ata(early_file) == [first, 0.0] and ata(late_file) == [14.0, 0.0]


def test_the_datasets_own_picks_and_estimates_reach_neither_file(tmp_path):
    """#327 scores an unrated card by its average pick, so the late file's must be late picks."""
    other = dataset()
    for card in other["card_ratings"].values():
        card["deck_colors"]["All Decks"].update(ata=2.0, gihwr_estimate=70.0)
    assert run(tmp_path, 2, other) == run(tmp_path, 2)


def test_pair_records_drafts_and_accepts_shards_of_the_same_sample(tmp_path):
    run(tmp_path, 2, unit_ids=("d2:0", "d0", "d2:1"))
    a, b = (early.read(str(tmp_path / n))["meta"]["early.py"] for n in ("early", "late"))
    assert (a.pop("part"), b.pop("part")) == ("early", "late") and a == b
    run_id = a.pop("run")
    assert a == {"day": 2, "start": "2026-01-02", "excluded": ["d0", "d2"]}
    pair = [tmp_path / "early", tmp_path / "late"]
    assert lab.rating_order(pair, ["d2:3"]) == lab.EARLY_LATE
    run(tmp_path, 2, unit_ids=("d0", "d2"))
    assert early.read(pair[0])["meta"]["early.py"]["run"] == run_id


@pytest.mark.parametrize("different_sample", (True, False))
def test_same_dates_do_not_make_two_runs_a_pair(tmp_path, different_sample):
    run(tmp_path, 2)
    first = tmp_path / "early_first"
    (tmp_path / "early").rename(first)
    if different_sample:
        run(tmp_path, 2, unit_ids=("d1", "d2"))
    else:
        data = dataset()
        data["card_ratings"]["1"]["name"] = "Another Card"
        run(tmp_path, 2, data)
    with pytest.raises(SystemExit, match="one early.py run"):
        lab.rating_order([first, tmp_path / "late"])


def test_quoted_names():
    assert early.average_picks(picks(), set(), date(2026, 1, 2), 1, 1)["Bear, the Second"] == 2.0
