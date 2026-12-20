import pytest

import experiment as ex

WEIGHT = "src.advisor.engine.DraftAdvisor.DECK_VALUE_WEIGHT"
RULES = (ex.Rule("C", at_least=0.1),)


def test_settings_hold_only_inside_even_after_an_error():
    from src.advisor import deck_builder
    from src.advisor.engine import DraftAdvisor

    shipped = DraftAdvisor.DECK_VALUE_WEIGHT
    with pytest.raises(RuntimeError):
        with ex.applied({WEIGHT: 0.25, "src.advisor.deck_builder.GLOBAL_DECK_CACHE": {}}):
            assert DraftAdvisor.DECK_VALUE_WEIGHT == 0.25
            raise RuntimeError
    assert DraftAdvisor.DECK_VALUE_WEIGHT == shipped
    assert deck_builder.GLOBAL_DECK_CACHE is not None


@pytest.mark.parametrize("path, error", [
    ("src.advisor.engine.DraftAdvisor.NO_SUCH_WEIGHT", AttributeError), ("src.no_such_module.X", AttributeError),
    ("no_such_package.X", ModuleNotFoundError)])
def test_a_misspelled_setting_is_an_error_and_changes_nothing(path, error):
    from src.advisor.engine import DraftAdvisor

    shipped = DraftAdvisor.DECK_VALUE_WEIGHT
    with pytest.raises(error):
        with ex.applied({WEIGHT: 0.25, path: 1}):
            pass
    assert DraftAdvisor.DECK_VALUE_WEIGHT == shipped


@pytest.mark.parametrize("bad", [
    {"arms": (ex.Arm("a"),)}, {"arms": (ex.Arm("a"), ex.Arm("a"))}, {"rules": ()}, {"on": "decks"},
    {"arms": (ex.Arm("a"), ex.Arm("b", draft=ex.Variant(settings={WEIGHT: 0})))}])
def test_an_experiment_that_cannot_answer_anything_is_refused(bad):
    with pytest.raises(ValueError):
        ex.Experiment(**{"arms": (ex.Arm("a"), ex.Arm("b")), "rules": RULES, "units": {"X": 1}, **bad})


def test_the_example_loads():
    import os

    e = ex.load(os.path.join(os.path.dirname(ex.__file__), "example.py"))
    assert [a.name for a in e.arms] == ["shipped", "bestC+"]
