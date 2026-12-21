"""What an experiment is made of: variants, arms and the rule (README.md).

An experiment file sets EXPERIMENT = Experiment(...). It is also read by
compare.py, which has no copy of the app, so it must not import src at the top:
name the app's settings by their path, and import inside functions.
"""

import importlib
import importlib.util
from contextlib import contextmanager
from dataclasses import dataclass, field


@dataclass(frozen=True)
class Variant:
    """A draft policy or a deck builder, as a change to what the app ships.

    settings: {"src.advisor.engine.DraftAdvisor.DECK_VALUE_WEIGHT": 0.5, ...}, in
        force only while this variant runs. Name the module that reads a value:
        one that imported it by name keeps its own copy.
    call: replaces the app's own step.
        Draft policy: call(app, pack, pool, pack_no, pick_no) -> {card name: score}.
        Deck builder: call(app, pool) -> the deck's card dicts.
        app is lab.App; app.advise and app.build are the shipped steps.
    """

    settings: dict = field(default_factory=dict)
    call: object = None


SHIPPED = Variant()


@dataclass(frozen=True)
class Arm:
    """One thing to compare: a draft policy and a deck builder. Arms that share a
    draft variant object share its drafts."""

    name: str
    draft: Variant = SHIPPED
    deck: Variant = SHIPPED


@dataclass(frozen=True)
class Rule:
    """One part of the pass rule, on arm - base for one measure.

    at_least: the estimate is this or more. ses: it is this many standard errors
    above zero. above, below: the whole 95% interval is above or below this.
    changed: only units where the two decks differ. Otherwise an unchanged deck
    counts as zero.
    """

    measure: str
    at_least: float = None
    ses: float = None
    above: float = None
    below: float = None
    changed: bool = False


@dataclass(frozen=True)
class Experiment:
    """arms[0] is the base. units: {set: how many drafts or pools were sampled}.

    on: "drafts", where each arm drafts the packs and then builds, or "pools",
    where every arm builds from the same real pool. each_set: the rules must hold
    in every set, or else on the equal-weight mean of the sets.
    """

    arms: tuple
    rules: tuple
    units: dict
    on: str = "pools"
    each_set: bool = True

    def __post_init__(self):
        names = [a.name for a in self.arms]
        if len(names) < 2 or len(set(names)) != len(names):
            raise ValueError(f"an experiment needs two or more arms with different names, got {names}")
        if self.on not in ("drafts", "pools"):
            raise ValueError(f"on must be drafts or pools, not {self.on!r}")
        if not self.rules:
            raise ValueError("write the rule before the run")
        if self.on == "pools" and any(a.draft != SHIPPED for a in self.arms):
            raise ValueError("every arm gets the same pool here, so a draft variant would do nothing")


def load(path):
    """The EXPERIMENT of an experiment file."""
    spec = importlib.util.spec_from_file_location("experiment_file", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.EXPERIMENT


def _owner(path):
    """(object, attribute) a dotted setting path names; the attribute must exist."""
    parts = path.split(".")
    for i in range(len(parts) - 1, 0, -1):
        try:
            obj = importlib.import_module(".".join(parts[:i]))
        except ModuleNotFoundError as e:
            if e.name and ".".join(parts[:i]).startswith(e.name):
                continue
            raise
        for name in parts[i:-1]:
            obj = getattr(obj, name)
        if not hasattr(obj, parts[-1]):
            raise AttributeError(f"no setting {path}")
        return obj, parts[-1]
    raise ModuleNotFoundError(f"no module in {path}")


@contextmanager
def applied(settings):
    """The settings in force, then put back even after an error."""
    old = []
    try:
        for path, value in settings.items():
            obj, name = _owner(path)
            old.append((obj, name, getattr(obj, name)))
            setattr(obj, name, value)
        yield
    finally:
        for obj, name, value in reversed(old):
            setattr(obj, name, value)
