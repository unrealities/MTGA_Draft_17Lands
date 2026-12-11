# AGENTS.md

Notes for agents working on this fork. Read `README.md` and `docs/` for how the
app works; this file covers only what's specific to our fork.

## Platform targets

- **Linux is the main target**: Arch Linux on **Sway (Wayland)**, with MTG Arena
  running through Steam/Proton. Tk runs under XWayland. Test here first.
- **macOS is second** (Apple Silicon Mac mini).
- **Windows is not a target.** Don't spend effort on Windows paths, packaging
  (`builder/Installer.iss`) or Windows CI. Don't break them on purpose, but
  don't test or maintain them either.

## Repository

- `origin`: https://github.com/BlaiseBaptist/MTGA_Draft_17Lands (our public fork)
- `upstream`: https://github.com/unrealities/MTGA_Draft_17Lands
- `main` is our branch: upstream plus our fixes and docs. Bring in upstream
  releases with `git fetch upstream && git merge upstream/main`.
- GitHub Actions stay disabled on the fork. Upstream's release workflow
  publishes releases on pushes to `main`, so don't enable Actions without
  removing or retargeting that workflow first.

## Machines

- **archlinux** (this Linux box): clone at `~/projects/MTGA_Draft_17Lands`.
  The installed tool is the upstream 4.30 binary in `~/projects/MTGA_Draft_Tool`
  (launcher: `~/.local/share/applications/mtga-draft-tool.desktop`). Its data
  and config live in `~/.config/MTGA_Draft_Tool`; treat that as user data.
  Work on copies of it, never on the live folder.
- **Blaise's Mac mini** (`ssh blaises-mini`): clone at `~/MTGA_Draft_17Lands`.

## Setup

```sh
uv venv -p 3.12 .venv
uv pip install -p .venv numpy==2.5.4 Pillow==13.0.0 pydantic==2.14.1 \
  requests==2.34.2 ttkbootstrap==2.2.5 numba==0.68.1 scipy==1.18.1 \
  pytest==9.1.1 responses==0.26.3 pyinstaller==6.22.3 \
  jaraco-text platformdirs importlib-metadata zipp
```

When run from source, the app uses the **current directory** as its data
folder (`src/constants.py:get_base_dir`). Run it from a scratch copy of the
data folder, not from the repo or from `~/.config/MTGA_Draft_Tool`.

## Tests

The UI tests need an X display. On Linux, run them headless inside `cage`
so no windows appear on the Sway desktop:

```sh
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
  cage -- env WAYLAND_DISPLAY= sh -c '.venv/bin/python -m pytest -q tests --ignore=tests/server'
```

Two tests fail under the headless display on unmodified upstream 4.35 too.
They're environmental, not regressions:
`tests/test_chart_layout.py::test_mana_curve_grows_with_display_scaling` and
`tests/test_dashboard_recap.py::TestDraftRecapLayout::test_short_pane_scrolls_instead_of_cropping`.

## Linux fixes we carry over upstream

1. **Missing cards.** Under Proton, `Player.log` reports the install path as a
   Wine drive path (`S:/steamapps/...`), so the Arena card database wasn't
   found. Without it, Arena IDs that 17Lands data doesn't know (reprints, new
   cube printings) were dropped from the pack list. Fixed in
   `src/file_extractor.py` by mapping the path through `<prefix>/dosdevices`.
2. **Popups that don't close.** The card tooltip is an always-on-top
   override-redirect window that closed only on the parent's `<Leave>`. Fixed in
   `src/ui/components.py` with a pointer watchdog plus Escape, focus-out and
   new-pick closing.
3. **Slow UI.** Every pick refreshed every bottom tab and restarted the deck
   builder. `src/ui/app_controller.py` now refreshes only the visible tab and
   marks hidden tabs stale. The 17Lands record lookup is rate-limited
   (`src/ui/dashboard_recap.py`).

## Planned: Rust port

We plan to port the tool to Rust. Keep the Python app working until the port
replaces it. The port must target Linux/Sway first and macOS second, and
must not depend on the Windows-only code paths.

## Commits

Author commits as `Blaise Baptist <blaise.baptist@gmail.com>`, signed with
Blaise's key. Don't add AI co-author or generated-by attribution.
