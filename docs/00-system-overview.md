# System Overview & Architecture

**Status:** Active | **Current Version:** 4.42 | **Target:** Architecture Specification

## 1. Introduction

The MTGA Draft Tool is a reactive desktop overlay for Magic: The Gathering Arena (MTGA). It functions as a sidecar process that monitors local game logs to infer draft state and provides real-time statistical advice based on data from 17Lands.com, augmented by deep local MTGA SQLite database queries.

## 2. Core Architecture

The system follows a uni-directional data flow, heavily utilizing background threading to ensure the UI remains responsive (Zero-Idle Fast Path).

```mermaid
graph TD
    %% Cloud ETL Pipeline
    Z[Cloud ETL Server] -->|Aggregates Daily| Y[GitHub Pages]
    Y -->|Downloads manifest.json| X(App Auto-Updater)

    %% Local App Flow
    A[MTGA Client] -->|Writes to| B(Player.log)
    A -->|Local SQLite DB| DB[(Raw_CardDatabase)]
    B -->|Tails File| C{Log Scanner}

    C -->|Event: Start Draft| D[Data Manager]
    X -->|Caches Active Sets| F[Local Storage]

    %% The Fallback
    D -.->|Manual Historical Fetch| E[17Lands API]
    E -.-> F

    C -->|Event: Pack Data| G[Advisor Engine]
    F -->|Card Stats & Tags| G
    DB -->|Resolves Unknown IDs (Zero-Day)| G

    H[Taken Cards Pool] -->|Current Deck State| G

    G -->|Calculate Score| I[Tabbed UI / Dashboard / Sealed Studio]
    I -->|Render| J((User Display))
```

## 3. Key Modules

| Module             | Function                                                                                                                                                                   | Dependencies     | Criticality                     |
| :----------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :--------------- | :------------------------------ |
| **Log Scanner**    | Tails `Player.log` on a background thread, executes normalized matching, manages state machine (Idle -> Drafting -> Sealed -> Game).                                       | OS File System   | **High** (App fails without it) |
| **Data Manager**   | Downloads/Caches cloud datasets. Handles 17Lands/Scryfall fallback (if data is missing/incomplete).                                                                        | 17Lands API      | **High**                        |
| **Advisor Engine** | Combines pair win rates weighted by sample size, color commitment, mana requirements and each card's contribution to the best deck the pool can build. | Card logic | High |
| **Deck Builder** | Shares `src/deck.py` with Sealed Studio. Ranks builds by Power, offers a 16-land alternative and runs simulation and optimization in the background. | Card logic | Medium |
| **Sealed Studio**  | A dedicated workspace for 90+ card pools featuring AI Shell Generation and a 1-to-1 MTGA-style visual CMC-stacked interface.                                               | Card Logic       | Medium                          |
| **Card rows** | `src/card_rows.py` turns a card into a row of any card table: the cell texts, in the chosen result format and with tier lists, and the row color. Views add only their own cells, such as the advisor's score. | Constants | Medium |

## 4. Operational Lifecycle

### Phase A — Startup

The scanner tracks byte offsets in `Player.log`. The simulator loads Numba on its first call, and set and update requests load TLS certificates on demand. The splash closes before any startup error dialog. With no installed dataset, the dashboard shows download instructions.

The dashboard restores its saved divider as the window grows. It ignores unusable saved positions and keeps the last usable setting while the pack table is hidden. A forced scan always queues a refresh so Reload can dismiss the overlay even when no draft is found.

### Phase B — The draft loop

The log watchdog polls for file changes every **500ms**; the UI drains its update queue every **100ms**.

Card getters read cached metadata only. Missing IDs are queued for a separate
`card-resolver` worker, which performs SQLite and Scryfall IO without holding the
scanner lock. It resolves against a private dataset snapshot and discards results
if the dataset is cleared or switched before completion. Successful resolution
queues a UI refresh even if the log has not grown. Failed lookups remain pending
with exponential retry delays of 5 seconds up to 5 minutes; failures are never
persisted as resolved cards.

1. **State: Waiting for Event**
   - Listens for: `[UnityCrossThreadLogger]==> Event_Join` or `"CardPool":[`
   - Action: Identify Set Code (e.g., "OTJ"). Download/Load JSON stats from 17Lands. Map local SQLite database for zero-day card names.

2. **State: Pack Review**
   - Listens for: `Draft.Notify` containing `PackCards` array.
   - Action:
     1. Retrieve stats for `CardsInPack`.
     2. Retrieve stats for `TakenCards` (User's pool).
     3. Pass data to **Advisor Engine**.
     4. Render UI Tables sorted by contextual "Score".

3. **State: Pick Confirmation**
   - Listens for: `Event_PlayerDraftMakePick`.
   - Action: Move selected `GrpId`(s) from "Pack" array to "TakenCards" array. Update "Signals" logic.

### Phase C: Shutdown

- Save window coordinates, sash locations, and column preferences to `config.json` via thread-safe atomic writes.

## 5. Constraints & Invariants

1. **Rate Limiting:** 17Lands and Scryfall API requests must be cached aggressively. The 17Lands multi-archetype downloader reuses validated raw caches for 12 hours and waits 1.5 seconds after network fetches; request failures propagate to the download UI. Retry behavior varies by integration; the manual card downloader does not implement automatic exponential backoff.
2. **Color Normalization:** All color strings must be sorted WUBRG (`GW` -> `WG`). The keys in 17Lands JSONs vary; the app normalizes them upon dataset ingestion to ensure dictionary lookups never fail.
3. **Manual Dataset Saves:** Validate raw card responses before caching and stage assembled datasets in Sets before atomically replacing the destination. A failed export preserves the prior file and active selection. See [External Integrations](04-external-integrations.md) for validation boundaries and regression coverage.
4. **Dataset Statistics:** Resolved-ID caches contain metadata only. Alternate IDs use the active dataset's ratings by name or remain unrated; statistics must not cross dataset boundaries.
5. **Mana Payment:** Advisor castability, splash checks, land demand and deck labels share `src/mana_cost.py`. Card colors remain rules metadata; hybrid payment needs only one option per symbol. See [Hybrid Mana](hybrid-mana.md) for the contract and simulator limitations.
