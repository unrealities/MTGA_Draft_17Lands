import gzip

import pytest

import pools
import ratings

HEAD = "expansion,draft_id,build_index,main_colors,won,opening_hand_Bear,drawn_Bear,tutored_Bear,deck_Bear,sideboard_Bear,deck_Plains,sideboard_Plains"


@pytest.fixture
def dump(tmp_path):
    """20 drafts, each with its second build first in the file."""
    lines = [HEAD]
    for i in range(20):
        lines += [f"X,d{i},1,W,True,1,0,0,9,9,17,0", f"X,d{i},0,W,False,1,0,0,2.0,1,17,3"]
    path = tmp_path / "games.csv.gz"
    with gzip.open(path, "wt") as f:
        f.write("\n".join(lines) + "\n")
    return str(path)


def test_a_pool_is_the_first_builds_deck_and_sideboard_without_basics(dump):
    got = pools.sample(dump, 20, "s")
    assert len(got) == 20 and all(p["pool"] == {"Bear": 3} for p in got)


def test_samples_repeat_and_leave_out_used_drafts(dump):
    ids = lambda **kw: [p["id"] for p in pools.sample(dump, 5, **kw)]
    first = ids(salt="s")
    assert first == ids(salt="s") and first != ids(salt="t")
    assert first == [p["id"] for p in pools.sample(dump, 20, "s")][:5]
    assert not set(first) & set(ids(salt="s", skip=set(first)))


def test_too_few_fresh_drafts_is_an_error(dump, tmp_path):
    with pytest.raises(SystemExit, match="only 20"):
        pools.main(["--games", dump, "--n", "21", "--salt", "s", "--any-draft", "--out", str(tmp_path / "p")])


def test_the_judges_drafts_are_whole_drafts(dump):
    assert len(pools.judges_drafts(dump, n=40)) == 20
    assert 1 <= len(pools.judges_drafts(dump, n=3)) <= 3


def test_every_build_of_a_draft_is_in_one_rating_half():
    assert {ratings.half("abc"), ratings.half("abc:0"), ratings.half("abc:7")} == {ratings.half("abc")}
    assert {ratings.half(f"d{i}") for i in range(50)} == {1, 2}


def test_halves_count_their_own_drafts_games(monkeypatch):
    monkeypatch.setattr(ratings.holdout, "MIN_SAMPLES", 1)
    mine = {h: next(f"d{i}" for i in range(50) if ratings.half(f"d{i}") == h) for h in (1, 2)}
    lines = [HEAD, f"X,{mine[1]},0,W,True,1,0,0,1,0,17,0", f"X,{mine[2]},0,W,False,1,0,0,1,0,17,0"]
    data = {"card_ratings": {"1": {"name": "Bear", "deck_colors": {"All Decks": {"samples": 9, "gihwr": 50.0}}}}}
    a, b = ratings.halves(lines, data)
    rate = lambda d: d["card_ratings"]["1"]["deck_colors"]["All Decks"]["gihwr"]
    assert (rate(a), rate(b)) == (100.0, 0.0)
