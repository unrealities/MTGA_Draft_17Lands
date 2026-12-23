"""Keep all pytest suites and their child processes off the user's preferences."""

from tempfile import TemporaryDirectory

import pytest


# Configuration creates the file and binds default arguments at import time.
# Set the directory before even the child conftests can import the app.
_preferences = TemporaryDirectory(prefix="mtga-pytest-")
_env = pytest.MonkeyPatch()
_env.setenv("MTGA_DRAFT_TOOL_CONFIG_DIR", _preferences.name)


def pytest_unconfigure():
    _env.undo()
    _preferences.cleanup()
