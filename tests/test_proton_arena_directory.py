"""Proton logs the Arena install as a Wine drive path; map it to the Unix path."""
import os
import sys

import pytest

from src.file_extractor import retrieve_arena_directory


@pytest.mark.skipif(sys.platform == "win32", reason="Wine paths only exist on Linux/macOS")
def test_wine_drive_path_maps_through_dosdevices(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "platform", "linux")
    steam = tmp_path / "Steam"
    data = steam / "steamapps" / "common" / "MTGA" / "MTGA_Data"
    data.mkdir(parents=True)

    prefix = tmp_path / "compatdata" / "2141910" / "pfx"
    (prefix / "dosdevices").mkdir(parents=True)
    os.symlink(steam, prefix / "dosdevices" / "s:")

    log_dir = prefix / "drive_c" / "users" / "steamuser" / "AppData" / "LocalLow"
    log_dir.mkdir(parents=True)
    log = log_dir / "Player.log"
    log.write_text("Mono path[0] = 'S:/steamapps/common/MTGA/MTGA_Data/Managed'\n")

    assert retrieve_arena_directory(str(log)) == os.path.realpath(data)


@pytest.mark.skipif(sys.platform == "win32", reason="Wine paths only exist on Linux/macOS")
def test_unmapped_drive_returns_empty_without_fallback(tmp_path, monkeypatch):
    monkeypatch.setattr(sys, "platform", "linux")
    monkeypatch.setattr("src.constants.LOCAL_DATA_FOLDER_PATH_LINUX", "", raising=False)
    log = tmp_path / "pfx" / "drive_c" / "Player.log"
    log.parent.mkdir(parents=True)
    log.write_text("Mono path[0] = 'Q:/nowhere/MTGA_Data/Managed'\n")

    assert retrieve_arena_directory(str(log)) == ""
