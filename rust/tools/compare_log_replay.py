#!/usr/bin/env python3
"""Compare Python and Rust ArenaScanner state after each appended log chunk.

Uses the repository's public fixtures by default. Optional input logs are read
only; both scanners receive independent scratch copies and write scratch state.
"""
from __future__ import annotations

import argparse
from contextlib import chdir
from itertools import islice
import json
import logging
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO))


def json_sets(sets):
    """Serialize the shared public fixture's SetDictionary for Rust."""
    return {
        "version": sets.version,
        "latest_set": sets.latest_set,
        "data": {key: vars(value) for key, value in sets.data.items()},
        "special_events": [vars(event) for event in sets.special_events],
    }


def py_snapshot(scanner, started, changed):
    slot = (
        (scanner.current_pick - 1) % scanner.number_of_players
        if scanner.current_pick and scanner.number_of_players
        else None
    )
    return {
        "start_changed": started,
        "data_changed": changed,
        "event": dict(zip(("set", "label"), scanner.retrieve_current_limited_event())),
        "draft_type": scanner.draft_type,
        "players": scanner.number_of_players,
        "cards_per_pick": scanner.cards_per_pick,
        "position": {"pack": scanner.current_pack, "pick": scanner.current_pick},
        "draft_id": scanner.current_draft_id,
        "pack": [] if slot is None or slot >= len(scanner.pack_cards) else scanner.pack_cards[slot],
        "pool": scanner.taken_cards,
        "picked": scanner.picked_cards,
        "history": scanner.draft_history,
    }


def chunks(lines, mode):
    if mode == "whole":
        yield "".join(lines)
    elif mode == "split":
        for line in lines:
            halfway = len(line) // 2
            yield line[:halfway]
            yield line[halfway:]
    else:
        lines = iter(lines)
        while batch := list(islice(lines, mode)):
            yield "".join(batch)


def chunk_mode(value):
    if value in ("whole", "split"):
        return value
    if value.isascii() and value.isdecimal() and int(value) > 0:
        return int(value)
    raise argparse.ArgumentTypeError("use split, whole, or a positive line count")


def build_driver():
    command = [
        "cargo", "build", "--locked", "--quiet", "-p", "mtga_core",
        "--example", "log_replay", "--message-format=json",
    ]
    result = subprocess.run(command, cwd=REPO / "rust", text=True, capture_output=True)
    driver = None
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message["reason"] == "compiler-message" and message["message"]["rendered"]:
            print(message["message"]["rendered"], file=sys.stderr, end="")
        if message["reason"] == "compiler-artifact" and message.get("executable"):
            if message["target"]["name"] == "log_replay":
                driver = message["executable"]
    if result.returncode:
        print(result.stderr, file=sys.stderr, end="")
        result.check_returncode()
    if driver is None:
        raise RuntimeError("Cargo did not report the log_replay executable")
    return driver


def compare(label, lines, mode, root, scanner_class, sets, sets_json, driver):
    with tempfile.TemporaryDirectory(dir=root) as scratch:
        scratch = Path(scratch)
        py_log = scratch / "py-Player.log"
        py_log.touch()
        scanner = scanner_class(str(py_log), sets, retrieve_unknown=False)
        scanner.state_file = str(scratch / "active_draft_state.json")
        scanner.log_enable(False)
        command = [
            driver, str(scratch / "rs-Player.log"),
            str(scratch / "rust-state"), str(sets_json),
        ]
        with subprocess.Popen(
            command, cwd=REPO / "rust", text=True,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        ) as rust:
            try:
                steps = 0
                for steps, chunk in enumerate(chunks(lines, mode), 1):
                    with py_log.open("a", encoding="utf-8", newline="") as handle:
                        handle.write(chunk)
                    expected = py_snapshot(
                        scanner, scanner.draft_start_search(), scanner.draft_data_search()
                    )
                    rust.stdin.write(json.dumps({"append": chunk}) + "\n")
                    rust.stdin.flush()
                    result = rust.stdout.readline()
                    if not result:
                        raise RuntimeError(f"Rust replay driver ended at step {steps}")
                    actual = json.loads(result)
                    if actual != expected:
                        fields = ", ".join(
                            k for k in sorted(actual.keys() | expected.keys())
                            if actual.get(k) != expected.get(k)
                        )
                        raise AssertionError(
                            f"{label} [{mode}] step {steps} differs: {fields}"
                        )
                rust.stdin.close()
                if rust.wait() != 0:
                    raise RuntimeError("Rust replay driver failed")
                print(f"{label} [{mode}]: {steps} matching snapshots")
            finally:
                if rust.poll() is None:
                    rust.terminate()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", nargs="*", help="public fixture names (default: all)")
    parser.add_argument("--log", action="append", type=Path, default=[],
                        help="optional text log, opened read-only; can be repeated")
    parser.add_argument("--chunks", action="append", type=chunk_mode,
                        help="split each line, replay whole, or batch N lines; can be repeated")
    args = parser.parse_args()
    paths = [path.resolve(strict=True) for path in args.log]
    modes = args.chunks or ["split", 1, 5, "whole"]
    driver = build_driver()

    with tempfile.TemporaryDirectory(prefix="mtga-log-parity-") as directory:
        root = Path(directory)
        home = root / "home"
        home.mkdir()
        # Python constants capture the working directory at import.
        env = {"HOME": str(home), "XDG_CONFIG_HOME": str(home / ".config")}
        with chdir(root), patch.dict(os.environ, env):
            from src.log_scanner import ArenaScanner
            from tests import test_log_scanner_data as data
            logging.disable(logging.CRITICAL)

            sets = data.TEST_SETS
            sets_json = root / "sets.json"
            sets_json.write_text(json.dumps(json_sets(sets)), encoding="utf-8")
            fixtures = args.fixtures or (
                [] if paths else sorted(
                    name for name, entries in vars(data).items()
                    if name.isupper() and "ENTR" in name and isinstance(entries, list)
                )
            )
            for name in fixtures:
                entries = getattr(data, name, None)
                if not isinstance(entries, list):
                    parser.error(f"unknown fixture: {name}")
                for mode in modes:
                    lines = (line + "\n" for _label, _expected, line in entries)
                    compare(name, lines, mode, root, ArenaScanner, sets, sets_json, driver)
            for path in paths:
                for mode in modes:
                    with path.open(encoding="utf-8", errors="replace", newline="") as lines:
                        compare(path.name, lines, mode, root, ArenaScanner, sets, sets_json, driver)


if __name__ == "__main__":
    main()
