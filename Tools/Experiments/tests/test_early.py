import gzip
import json
from datetime import date

import pytest

import early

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


def run(tmp_path, day):
    out = [str(tmp_path / "early"), str(tmp_path / "late")]
    early.main(["--games", write(tmp_path / "g", "".join(games())), "--picks", write(tmp_path / "p", "".join(picks())),
                "--dataset", write(tmp_path / "d", json.dumps(dataset())),
                "--units", write(tmp_path / "u", json.dumps([{"id": "d0"}])), "--day", str(day), "--out", *out])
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


def test_average_picks_are_those_days_picks(tmp_path):
    ata = lambda d: [c["deck_colors"]["All Decks"]["ata"] for c in d.values()]
    # Pick 1 on day 1, pick 5 on day 2. The unit's own pick and February's don't count.
    assert ata(run(tmp_path, 1)[0]) == [1.0, 0.0] and ata(run(tmp_path, 2)[0]) == [3.0, 0.0]


def test_quoted_names():
    assert early.average_picks(picks(), set(), date(2026, 1, 2), 1)["Bear, the Second"] == 2.0
