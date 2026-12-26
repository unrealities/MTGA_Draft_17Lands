import sys

import bump_version


def test_patch_keeps_trailing_zero_in_every_release_file(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    constants = tmp_path / "src" / "constants.py"
    installer = tmp_path / "builder" / "Installer.iss"
    constants.parent.mkdir()
    installer.parent.mkdir()
    constants.write_text('APPLICATION_VERSION = "4.39"\nPREVIOUS_APPLICATION_VERSION = "0438"\n')
    installer.write_text("AppVersion=4.39\nOutputBaseFilename=MTGA_Draft_Tool_V0439\n")
    commands = []
    monkeypatch.setattr(bump_version, "run_cmd", commands.append)
    monkeypatch.setattr(sys, "argv", ["bump_version.py"])
    monkeypatch.setattr("builtins.input", lambda _: "n")

    bump_version.main()

    assert constants.read_text() == 'APPLICATION_VERSION = "4.40"\nPREVIOUS_APPLICATION_VERSION = "0439"\n'
    assert installer.read_text() == "AppVersion=4.40\nOutputBaseFilename=MTGA_Draft_Tool_V0440\n"
    assert "RELEASE NOTES 4.40 " in (tmp_path / "release_notes.txt").read_text()
    assert commands == [["poetry", "version", "4.40"]]
