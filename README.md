# MTGA_Draft_17Lands

Magic: The Gathering Arena draft tool that utilizes 17Lands data.

**Version 4.39.** The Draft Advisor uses your color pair's win rates consistently across picks and builds fewer candidate decks per pick. Incomplete set downloads retry at the next start. Update checks now read the version from the release tag. See the [release notes](release_notes.txt).

**This application will automatically support new sets as soon as the sets are released on Arena _and_ the data is available on the [17Lands card ratings](https://www.17lands.com/card_ratings) page.**

**Supported Events:** Premier Draft, Traditional Draft, Quick Draft, Pick-Two Draft, Contender Draft, Sealed, Traditional Sealed, Arena Direct, and Cube.

## Table of Contents

- [Security, Verification & macOS Gatekeeper](#security-verification--macos-gatekeeper)
- [Run Steps: Standalone App (Windows / macOS / Linux)](#run-steps-standalone-app-windows--macos--linux)
- [Run Steps: Python (Windows / macOS / Linux)](#run-steps-python-windows--macos--linux)
- [Marquee Features](#marquee-features)
- [UI Navigation & Tabs](#ui-navigation--tabs)
- [Settings & Preferences](#settings--preferences)
- [File Locations](#file-locations)
- [Tier Lists (API-Based)](#tier-lists-api-based)
- [Signal Detection (Beta)](#signal-detection-beta)
- [Troubleshooting](#troubleshooting)
- [Development & Documentation](#development--documentation)

---

## Security, Verification & macOS Gatekeeper

Because this is a free, open-source community project, the application is not signed with a paid Apple Developer Certificate ($100/year). As a result, macOS and Windows SmartScreen will flag the application as an "Unidentified Developer."

Our GitHub Actions pipeline generates **SHA-256 checksums** for release assets and includes them in the release notes on the [Releases page](https://github.com/unrealities/MTGA_Draft_17Lands/releases). Compare your downloaded file's hash with its published checksum to detect a mismatch.

Automatic dataset updates accept only dataset filenames confined to the Sets folder. Downloads must match the manifest's SHA-256 checksum, stay within size limits, and contain valid dataset metadata and card ratings before replacing cached data. Rejected updates keep the cached copy and show a sync message. These checks protect file integrity; the publisher is still trusted through HTTPS and GitHub Pages.

**Mac Users: Bypassing the "App is Damaged" or "Malware" prompt**
macOS actively quarantines unsigned apps downloaded from the internet. To run the app safely:

1. Open **Terminal** (Command + Space -> "Terminal").
2. Type `xattr -cr ` (make sure to include the space at the end!).
3. Drag and drop the `MTGA_Draft_Tool.app` from your Applications folder directly into the Terminal window.
4. Press **Enter**. You can now double-click the app to open it normally.

---

## Run Steps: Standalone App (Windows / macOS / Linux)

- **Step 1:** Download the latest release for your operating system from the [releases page](https://github.com/unrealities/MTGA_Draft_17Lands/releases).
- **Step 2:** Install/Extract the application:
  - **Windows:** Unzip and double-click the installer executable. *(Run as administrator if installing to restricted folders like Program Files).*
  - **macOS:** Unzip the downloaded file and drag `MTGA_Draft_Tool.app` to your Applications folder. *(See the Security section above if macOS blocks the app from running).*
  - **Linux:** Extract the `.tar.gz` file and run the executable.
- **Step 3:** In MTG Arena, go to **Options -> Account**, and check the **Detailed Logs (Plugin Support)** check box.
- **Step 4:** Launch the `MTGA_Draft_Tool` application.
- **Step 5:** The app will automatically sync data for the active Arena events. You can click the **Datasets** tab to manually download historical sets or custom date ranges.
  - *Note: If MTG Arena is installed on a secondary drive/custom folder and dataset downloads fail, click `File -> Locate MTGA Data Folder...` so the app can find your local card database.*
- **Step 6:** Configure the tool through `File -> Preferences...`.
- **Step 7:** Start a draft or sealed event in MTG Arena!

---

## Run Steps: Python (Windows / macOS / Linux)

- **Step 1:** [Download](https://github.com/unrealities/MTGA_Draft_17Lands/archive/refs/heads/main.zip) and unzip the repository.
- **Step 2:** Download and install **Python 3.12**.
- **Step 3:** Confirm that you're running Python 3.12 by opening the terminal and entering `python --version` (or `python3 --version`).
- **Step 4:** Install the Poetry package manager by entering `pip install poetry`.
- **Step 5:** Navigate to the unzipped repository folder in your terminal and install the dependencies by entering `poetry install`.
- **Step 6:**
  - *(Mac Only)* Install web certificates by going to `/Applications/Python 3.12/` and double-clicking the file `Install Certificates.command`.
  - *(Linux only)* [Install Tkinter](https://tkdocs.com/tutorial/install.html#installlinux) via your package manager (e.g., `sudo apt-get install python3-tk`).
- **Step 7:** In MTG Arena, go to **Options -> Account**, and check the **Detailed Logs (Plugin Support)** check box.
- **Step 8:** Start the application by opening the terminal and entering `poetry run python main.py`.
- **Step 9:** If the application asks you for the location of the Arena player log, click `File -> Read Player.log` and select your MTGA `Player.log` file.
- **Step 10:** The app will automatically download 17Lands data for currently active sets in the background.
- **Step 11:** Start your draft in Arena.

---

## Marquee Features

- **Compositional Brain (v5.5):** A custom tactical engine that calculates a 0-100 `VALUE` score for cards in your pack. It dynamically weights raw Z-Score power, archetype win rates, color lane commitment, castability, and each card's value to the deck your pool can build to suggest optimal picks. Look for the ⭐ symbol for elite "Bomb" picks. You can turn it off under `File -> Preferences...`.
- **Suggest Deck** ranks builds by Power. The Safe Core label identifies a consistent build, even when a higher-scoring splash deck comes first.
- **Auto-Optimize Deck** improves your 40-card deck one spell at a time. It checks up to 25 swaps, makes the one that improves Power most, and repeats until none of the swaps checked helps. The result lists every swap. Each time, it tries your five lowest-rated spells against the five highest-rated sideboard spells that fit the deck's spell colors. Ratings are games-in-hand win rates for the two colors with the most mana symbols, or All Decks for cards missing a pair rating. Decks imported from Suggest Deck keep their original main and splash colors for scoring until you manually change the spells. If no swap raises Power at the start, the deck stays as it is. Use Auto Lands to adjust your mana base.
- **Sealed Studio:** A fully interactive drag-and-drop workspace specifically tailored for Sealed deckbuilding. Features an AI Shell Generator that automatically builds the top 3 mathematically optimal deck variants for your specific pool (e.g., Safe 2-Color, Greedy Splash, Aggro Curve). Saved sessions are isolated by Arena entry, restored decks respect the current pool, and clipboard imports keep sideboard cards out of the main deck.
- **Mana Base Tools:** Auto Lands uses the pip-based mana allocation rule to fill the land slots of a 40-card deck, counting every card copy. Nonbasic lands trimmed to make room move to the sideboard. It no longer searches simulated land permutations. Hybrid costs use a color the deck can pay rather than requiring both halves; generic and Phyrexian alternatives do not force an extra color. The advisor, splash checks and deck labels share these payment rules. The simulator reads land abilities and checks for a distinct legal target still in the library for each fetch land. It allows one land drop per turn and shares a mana budget across ramp cards. See [Hybrid Mana](docs/hybrid-mana.md) for the payment rules and limitations.
- **Automated Cloud Datasets:** The Cloud ETL Pipeline compiles and distributes the latest 17Lands telemetry every day, using [MTGpile's Arena schedule](https://mtgpile.com/api/v1/events/arena/all.json), compiled from Wizards of the Coast's published schedules, to select active supported sets and formats. When you open the app, it syncs the data for active Arena events in the background. View the [live dataset calendar](https://unrealities.github.io/MTGA_Draft_17Lands/calendar.html), including the source update date, or read the [ETL documentation](docs/05-server-etl-pipeline.md).
- **Event-Matched Statistics:** Startup and live scanning select statistics for the detected set and event format, including Pick-Two Traditional/Quick Draft and Traditional Sealed. A matching dataset you previously selected is retained; otherwise All users is preferred, followed by an available group for the same event. Resolved card IDs cache metadata only, so switching datasets cannot carry over old win rates. If no dataset matches the event, prior statistics are cleared; download the missing event from Datasets or select a dataset manually.
- **Zero-Day Card Recognition:** Missing card metadata is resolved from your local MTG Arena SQLite database, with Scryfall as a fallback, in a background worker. The draft window stays responsive, and failed lookups retry automatically instead of permanently hiding cards.
- **Mini Mode:** Click the `Mini Mode` button to hide the main dashboard and display a compact, draggable, always-on-top window. Click a tier column to sort the pack. Mini Mode keeps that order as new packs arrive.
- **Dynamic Columns:** You can customize the columns displayed in any table (Pack, Card Pool, Compare) by **Right-Clicking the column header**. Add specific 17Lands stats or remove ones you don't need. The app remembers your layout automatically.
- **Themes & Mana Flairs:** Under the `Theme` menu, you can select custom "Mana Flairs" (Forest, Island, Swamp, Mountain, Plains, Wastes) or fall back to your Native OS System theme.

---

## UI Navigation & Tabs

The application is structured into a collapsible Live Dashboard and several functional workspace tabs:

### Live Dashboard
- **Advisor Recommendations:** Explains the mathematical reasoning behind the top 3 cards in the current pack.
- **Live Pack:** Displays the cards currently offered to you with their tactical scores.
- **Seen Cards (Wheel Tracker):** Tracks cards you passed previously in the draft. Wheel percentages are shown only for eight-player, one-card drafts, before pick 9 and while at least 9 cards remain in the pack. Pick-Two and other pod sizes retain returned-pack tracking without a percentage.
- **Sidebar:** Contains visual "Open Lane" Signal detection, your current Mana Curve, and your Pool Balance (Creatures/Spells/Lands). You can click on the headers of these panels to collapse them.

### Application Tabs
- **Datasets:** Manage, download, and update 17Lands card data locally. Type part of a set name in **SET** to filter the scrolling list, then select the set or press Enter to commit a unique match. Active sets appear first. Unknown or ambiguous text returns to the last valid selection. Provides detailed download summaries, including exactly how many MTGA cards were successfully matched with 17Lands telemetry data. Choose a **Time Period** (All Time, Latest Event, Last Week, etc.) to match 17Lands. Right-click an unwanted dataset and choose **Delete Dataset** to remove it and prevent automatic downloads from bringing it back. **Clear Inactive Datasets** removes all downloaded datasets except the active one and prevents them from returning on restart. Switch to another active dataset first if needed. **Restore Deleted Datasets** allows those datasets to sync again; manual downloads remain available. **Reset Dataset Cache** (formerly Clear Set History) deletes cached data and downloads fresh copies on restart while preserving deletion and cleanup exclusions.
- **Card Pool:** View the cards you have drafted. Features a **"Switch to Visual View"** button to stack your cards into mana curve columns exactly like MTG Arena does.
- **Deck Builder:** A fully interactive deck construction environment combining Auto-Generation and manual Custom building. Suggested builds use overall card ratings and score splashes by the number of splash spell copies. It shows up to five decks, none more than 5 Power behind the first unless it is the Safe Core. The first deck is also offered with 16 lands and one more spell; Power doesn't compare land counts, so that choice is yours. The custom builder includes **Auto Lands**, a basics toolbar, and live deck size validation.
- **Comparisons:** Search and add multiple cards to directly compare their stats side-by-side.
- **Tier Lists:** Import and manage custom tier lists from the 17Lands API.

---

## Settings & Preferences

Access Settings via `File -> Preferences...`

- **Win Rate Format:** Switch the results for win rate fields (GIHWR, OHWR) between a Percentage (55.0%), a 5-point Rating scale, or Grades (A+ to F).
- **Deck Filter Format:** Switch the Deck Filter dropdown to display either color permutations (e.g., UB, BG) or guild/shard names (e.g., Dimir, Golgari).
- **UI Scale:** Increase or decrease the application text and image sizes globally (from 40% up to 250%). Perfect for smaller laptop displays or massive 4k monitors.
- **Highlight Row by Mana Cost:** Colors the background of table rows based on the card's color identity.
- **Auto-Switch Deck Filter to Best Colors:** When the filter is set to "Auto", the app tracks your picks and will automatically switch to displaying data for your confirmed color pair once your lane is identified.
- **Enable Draft Log Creation:** Records the draft step-by-step in a readable log file within the `./Logs` folder. Your account inventory (currency and cosmetics) is left out.
- **Show Draft Advisor:** Turn off to hide the Advisor panel and the Mini Mode Advisor tab and skip the advisor's work on each pick. The Value column and the ⭐ pack markers come from the advisor, so they go blank too.

---

## File Locations

The application stores your settings and data in specific locations to ensure they persist across updates.

### Configuration (`config.json`)
The application looks for the configuration file in the following order:
1. **Local Folder:** If `config.json` exists in the same folder as the application, it is used (Portable Mode).
2. **System User Folder:**
   - **Windows:** `%APPDATA%\MTGA_Draft_Tool\config.json`
   - **Mac:** `~/Library/Application Support/MTGA_Draft_Tool/config.json`
   - **Linux:** `~/.config/MTGA_Draft_Tool/config.json`

### Datasets & Logs
- Downloaded card data is stored in the `Sets` folder.
- Custom Tier lists are stored in the `Tier` folder.
- Application debug logs are stored in the `Debug` folder, and draft logs are in the `Logs` folder.

---

## Tier Lists (API-Based)

MTGA_Draft_17Lands features integrated support for downloading and using 17Lands tier lists directly within the application.

1. Go to the **Tier Lists** tab in the application.
2. Enter the 17Lands tier list URL and a custom label, then click Download.
3. Once downloaded, **Right-Click** the header of any table (like the Live Pack table), go to `Add Column`, and select your new tier list!

---

## Signal Detection (Beta)

This feature attempts to identify "Open Lanes" by analyzing the cards passed to you during the draft.

- **How it works:** The tool scans every pack you see in **Pack 1** and **Pack 3**. It calculates a "Signal Score" for every card based on its quality (GIHWR) and how late you are seeing it compared to its Average Taken At (ATA).
- **The Table:** The "Open Lanes" bar chart in the sidebar sums up these scores. A High Score (20+) typically suggests a very open lane, meaning your neighbors are not drafting that color.

---

## Troubleshooting

### Known Issues
- **Missing cards after restarting Arena:** Arena creates a new log after every restart. The application cannot track cards picked prior to an Arena restart.

### Desyncs & Missed Picks
The application features robust crash-recovery and state persistence. If you close the app mid-draft (or MTG Arena crashes), simply reopening the app will instantly resume your draft exactly where you left off.

If the log file ever severely desyncs, click the **Reload** button in the main dashboard. This will wipe the application's current memory, rapidly re-read the entire log file from the beginning, and cleanly reconstruct your draft state.

### Arena Log Issues
If the application cannot detect an active event, click `File -> Read Player.log` and ensure the proper file is selected.

### Custom Installation Folders
If MTG Arena is installed in a non-standard directory (e.g., a secondary Steam library drive), the application might fail to automatically locate the local MTGA card database, causing dataset downloads to fail. To fix this, click `File -> Locate MTGA Data Folder...` in the top menu bar and select your custom `MTGA_Data` folder.

### Dataset Sync Rejections

Automatic sync downloads only sets listed as live in the server manifest's `active_sets`. Hosted historical sets remain available through manual downloads, and existing local historical datasets are retained without automatic refresh. An empty live-set list downloads nothing; missing or malformed live-set metadata skips sync instead of downloading the archive.

If a draft starts before its dataset is available, open **Datasets**, enter the set code, press Enter, and choose the event format. For Dominaria, enter `DAR` or `DOM` and select **PremierDraft** for a Premier Draft. Dominaria United uses `DMU`. When the warehouse is over a day behind, the picker uses the announced calendar to show current sets first. You can download them manually while automatic updates catch up.

If a dataset update fails its checksum, size, or structure checks, the app keeps its cached copy. Retry the sync when the publisher has corrected the file. If the detected event has no matching dataset, use the Datasets tab to download that set and format. Debug logs contain the rejection reason.

### Manual Dataset Download Failures

Manual downloads reject malformed 17Lands card fields before caching them. Unusable raw caches are fetched again automatically; missing or null statistics remain supported. If the server response is invalid, retry later and check the debug log for the affected field.

Downloaded datasets are written to a temporary file and checked before replacing an existing file. If saving fails, the app reports an error, preserves the previous dataset file, and keeps the active dataset selection. Check available disk space and write access to the Sets folder before retrying.

---

## Development & Documentation

For developers looking to contribute, fork, or understand the architecture of this application, please refer to the markdown specifications located in the `/docs` directory of this repository:

- `00-system-overview.md`
- `01-domain-models.md`
- `02-log-parsing-rules.md`
- `03-business-logic.md`
- `04-external-integrations.md`
- `05-server-etl-pipeline.md`
- [Hybrid mana payment rules and simulator limitations](docs/hybrid-mana.md)

The deck score's weights are fit to 17Lands game results with the scripts in
[`Tools/DeckScoreFit`](Tools/DeckScoreFit/README.md), which also test the
advisor's six pick rules against those results
([protocol and results](experiments/2026-11-03-rule-targets/RESULTS.md)).
The [card-rating experiment](experiments/2026-11-03-rating-parts/RESULTS.md)
compares held-out deck predictions, and the
[pair-parts experiment](experiments/2026-11-08-pair-parts/RESULTS.md)
separates pair strength from card fit. The [AdvisorReplay tools](Tools/AdvisorReplay/README.md)
measure lane accuracy, preserve pick order when reconstructing pools, and can
replay drafts on ratings rebuilt without those drafts' games. An optional
simulation lets each advisor pick its own cards and grades both resulting decks
with the same deck scorer.
The [Experiments guide](Tools/Experiments/README.md) shows how to compare
draft policies or deck builders on the same sample using separate ratings
for building and grading.

See the [lane-accuracy results](experiments/2026-11-15-lane-accuracy/RESULTS.md)
and [joint-removal replay](experiments/2026-11-15-joint-removals/RESULTS.md)
for evidence and limitations. These observational results do not establish the
effect of changing an app user's picks.

### Environment Setup

1. **Install Python 3.12**
2. **Install Poetry:** `pip install poetry`
3. **Install Dependencies:**
   ```bash
   poetry install
   ```

### Running Tests

This project uses `pytest` with `pytest-cov` for unit testing.

Pytest sets `MTGA_DRAFT_TOOL_CONFIG_DIR` to a temporary directory before importing
the app. This keeps test preferences separate from both the checkout's `config.json`
and the installed app's settings. Scanner tests also use a temporary draft state file.

```bash
poetry run pytest tests/
poetry run pytest Tools/AdvisorReplay/tests
poetry run pytest Tools/DeckScoreFit/tests
poetry run pytest Tools/Experiments/tests
```

To run tests with coverage reporting:
```bash
poetry run pytest tests/ --cov=src
```

### Continuous Integration

Every pull request runs two jobs: the full Python test suite on Linux/Python 3.12
with coverage, and the JavaScript tests. The CI workflow runs Python 3.12, 3.13
and 3.14 on Linux, macOS and Windows every Sunday at 08:17 UTC. Weekly runs also
audit Python and JavaScript dependencies. CI can be dispatched manually with
`full_matrix=true` to run the same extended checks on a branch.

Before releasing, run **Build & Publish Release** on the release branch with
**publish disabled** (the default). This runs all nine Python combinations,
JavaScript tests, dependency audits, and builds and smoke-tests the three platform
packages without publishing. The same checks gate automatic publication after
merging to `main` or `master`. Automatic releases use the registered macOS ARM64
runner labeled `mtga-release` with preinstalled Python 3.12, 3.13 and 3.14 in the
runner tool cache; set the repository Actions variable
`MTGA_RELEASE_MACOS_RUNNER=hosted` to opt back into GitHub-hosted macOS.
For manual dispatches, choose `local_macos` to use the registered runner or leave
it unchecked to use GitHub-hosted macOS. To recover publication after merge,
dispatch the workflow on the merged branch with `publish` enabled.

### Automated Releases & Version Management

GitHub Actions runs the release workflow on pushes to `main` or `master`. It derives the tag from `APPLICATION_VERSION` in `src/constants.py`, uses the top entry in `release_notes.txt` for the release body, and publishes the macOS, Linux, and Windows packages with their SHA-256 hashes. A version already published for another commit is not overwritten: the builds and tests still run, but publishing waits for a version bump. A retry for the same tagged commit can finish an interrupted release.

The Python dependency audit remains blocking. Pillow 13.0.0 has an upstream [ImageMath advisory](https://github.com/advisories/GHSA-rr9w-vmjp-9cg9) with no patched release as of December 23, 2026. The app does not use the affected operators; PyInstaller explicitly excludes both modules and a frozen-executable check verifies their absence. CI temporarily ignores only CVE-2026-137940 for exactly Pillow 13.0.0 until January 15, 2027 UTC. Upgrade Pillow and remove the exception as soon as a fixed release is available. All other advisories remain blocking.

**The Workflow:**

1. On your feature branch, run the bump script:
   - **Patch Bump (+0.01):** `poetry run python bump_version.py`
   - **Major Bump (+1.0):** `poetry run python bump_version.py major`
   - **Manual Set:** `poetry run python bump_version.py --set 4.50`
2. The script updates `src/constants.py`, `builder/Installer.iss` and `pyproject.toml`, prepends a placeholder to `release_notes.txt`, and asks: `Would you like to automatically commit and push these changes to your branch? (y/N)`.
3. Choose `N` to review the changes first. Choosing `y` immediately commits and pushes only the files updated by the script. Documentation edits still need a separate commit.
4. Replace the release-note placeholder with the changes since the previous release. Credit each change with the contributor's GitHub username and PR number, for example `(Chopezzz, #321)`. Give follow-up fixes their own credit when the authors differ.
5. Update the README version summary and the current version in `docs/00-system-overview.md`, then commit and push the release branch.
6. Validate the release branch as described above, then merge your Pull Request into your main branch. The release publishes automatically only after the full tests and all three platform builds and smoke tests pass.

Merging without a version bump replaces the downloads on the existing release after validation. Bump the version to preserve the previous downloads. The Linux build runs `--smoke-ui` under Xvfb to check Tk initialization, a themed combobox and Pillow image rendering in the packaged executable.

### Building Locally

If you need to test binary builds locally on your own machine instead of using GitHub Actions:

- **macOS / Linux:** 
  ```bash
  poetry run pyinstaller main.spec --clean
  ```
- **Windows:** Compile the source code using `poetry run pyinstaller main.spec --clean`, then open `builder/Installer.iss` with [Inno Setup](https://jrsoftware.org/isdl.php#stable) and click **Build -> Compile**.
