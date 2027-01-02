# tests/test_sealed_studio.py
import pytest
import tkinter
from unittest.mock import MagicMock, patch
from src.ui.windows.sealed_studio import SealedStudioWindow, is_sealeddeck_url
from src.configuration import Configuration
from src.ui.styles import Theme
from src.constants import DATA_FIELD_NAME

def test_clipboard_round_trip_keeps_sideboard_out_of_main():
    from types import SimpleNamespace
    from src.card_logic import copy_deck
    from src.sealed_logic import SealedSession

    main = [{"name": "Shared", "count": 23}, {"name": "Forest", "count": 17}]
    sideboard = [{"name": "Sideboard Only", "count": 1}]
    session = SealedSession("clipboard")
    session.load_pool(main + sideboard)
    studio = SimpleNamespace(
        session=session, clipboard_get=lambda: copy_deck(main, sideboard),
        _refresh_data=MagicMock(), _refresh_tabs=MagicMock(),
    )

    with patch("src.ui.windows.sealed_studio.messagebox") as dialogs:
        SealedStudioWindow._import_deck_from_clipboard(studio)

    imported, remaining = session.get_active_deck_lists()
    assert sum(c.get("count", 1) for c in imported) == 40
    assert "Sideboard Only" not in session.variants[session.active_variant_name].main_deck_counts
    assert remaining == sideboard
    dialogs.showinfo.assert_called_once_with("Success", "Deck imported successfully!", parent=studio)
    dialogs.showwarning.assert_not_called()
    dialogs.showerror.assert_not_called()


@pytest.mark.parametrize("heading", ["Sideboard", "Commander", "Companion"])
def test_clipboard_import_sections_preserve_main_missing_card_reporting(heading):
    from types import SimpleNamespace
    from src.sealed_logic import SealedSession

    session = SealedSession("clipboard_sections")
    session.load_pool([{"name": "Shared"}, {"name": "Other"}])
    studio = SimpleNamespace(
        session=session,
        clipboard_get=lambda: f"1 Shared\n1 Missing Main\n{heading}\n1 Other\n1 Missing Side\nDeck\n1 Forest",
        _refresh_data=MagicMock(), _refresh_tabs=MagicMock(),
    )
    with patch("src.ui.windows.sealed_studio.messagebox") as dialogs:
        SealedStudioWindow._import_deck_from_clipboard(studio)

    assert session.variants[session.active_variant_name].main_deck_counts == {"Shared": 1, "Forest": 1}
    assert dialogs.showwarning.call_args.args[0] == "Partial Import"
    assert "Missing Main" in dialogs.showwarning.call_args.args[1]
    assert "Missing Side" not in dialogs.showwarning.call_args.args[1]
    dialogs.showerror.assert_not_called()


@pytest.mark.parametrize(
    "url",
    [
        "https://sealeddeck.tech/abc123",
        "https://www.sealeddeck.tech/abc123",
        "HTTPS://SealedDeck.tech/abc123",
    ],
)
def test_sealeddeck_url_accepted(url):
    assert is_sealeddeck_url(url)


@pytest.mark.parametrize(
    "url",
    [
        r"C:\Windows\System32\calc.exe",
        r"\\attacker\share\payload.exe",
        "file:///C:/Windows/System32/calc.exe",
        "http://sealeddeck.tech/abc123",
        "https://evil.example/sealeddeck.tech",
        "https://sealeddeck.tech.evil.example/abc123",
        "https://sealeddeck.tech@evil.example/abc123",
        "https://sealeddeck.tech/abc 123",
        "https://sealeddeck.tech/abc\n123",
        "",
        None,
        123,
    ],
)
def test_sealeddeck_url_rejected(url):
    assert not is_sealeddeck_url(url)


class TestSealedStudio:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    @pytest.fixture
    def mock_app_context(self):
        context = MagicMock()
        context.orchestrator.scanner.current_draft_id = "test_sealed_123"

        # Configure the orchestrator to return valid math metrics so the AI engine doesn't crash
        mock_metrics = MagicMock()
        mock_metrics.get_metrics.return_value = (55.0, 3.0)
        context.orchestrator.scanner.retrieve_set_metrics.return_value = mock_metrics
        context.orchestrator.scanner.retrieve_tier_data.return_value = {}

        return context

    @pytest.fixture
    def mock_pool(self):
        return [
            {DATA_FIELD_NAME: "Plains", "types": ["Land", "Basic"], "count": 5},
            {
                DATA_FIELD_NAME: "Grizzly Bears",
                "types": ["Creature"],
                "cmc": 2,
                "colors": ["G"],
                "count": 2,
            },
            {
                DATA_FIELD_NAME: "Shock",
                "types": ["Instant"],
                "cmc": 1,
                "colors": ["R"],
                "count": 1,
            },
        ]

    def test_initialization_and_auto_shell(self, root, mock_app_context, mock_pool):
        """Verify the Sealed Studio boots up, parses the pool, and auto-generates shells."""
        mock_metrics = MagicMock()
        mock_metrics.get_metrics.return_value = (55.0, 3.0)

        # The engine requires at least 40 cards to mathematically generate shells safely
        for i in range(40):
            mock_pool.append(
                {
                    "name": f"Test Card {i}",
                    "colors": ["R"],
                    "cmc": 2,
                    "types": ["Creature"],
                    "deck_colors": {"All Decks": {"gihwr": 55.0}},
                }
            )

        # Disable the thread pool executor to make image loading synchronous and avoid lingering threads
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor") as mock_exec:
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, mock_metrics
            )

            # Explicitly trigger the auto-generate action
            studio._on_auto_generate()

            # Auto-generate should have created variants
            assert len(studio.session.variants) > 1

            # The active deck should be populated
            main_deck, sb = studio.session.get_active_deck_lists()
            assert len(main_deck) > 0 or len(sb) > 0

            # Verify UI toggle
            assert studio.view_mode == "visual"
            studio._toggle_view()
            assert studio.view_mode == "list"

    def test_stats_count_every_copy(self, root, mock_app_context):
        pool = [
            {"name": "Bear", "types": ["Creature"], "cmc": 2, "colors": ["G"],
             "mana_cost": "{1}{G}", "count": 23},
        ]
        mock_app_context.orchestrator.scanner.current_draft_id = "test_sealed_stats"
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), pool, MagicMock()
            )
        studio._add_all_to_deck()
        for _ in range(17):
            studio._add_basic("Forest")

        assert studio.lbl_comp_stats.cget("text") == (
            "Creatures: 23\nSpells: 0\nLands: 17\nAvg CMC: 2.00"
        )

    def test_filter_interactions(self, root, mock_app_context, mock_pool):
        """Verify that unchecking filter boxes removes cards from the pool views."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Move all cards to sideboard to test pool filtering
            studio._clear_deck()
            _, sb = studio.session.get_active_deck_lists()
            assert any(c["name"] == "Shock" for c in sb)

            # Uncheck spells
            studio.filter_vars["spells"].set(0)
            studio._refresh_data()

            # Shock should be gone from the Treeview (List Mode)
            # Switch to list mode to check the treeview
            studio.view_mode = "list"
            studio._apply_view_mode()
            studio._refresh_data()

            tree = studio.pool_manager.tree
            rows = tree.get_children()
            names = [tree.item(r)["values"][0] for r in rows]
            assert "Shock" not in names
            assert "Grizzly Bears" in names  # Creatures still checked

    @pytest.mark.parametrize("explicit_id, draft_id, expected", [
        (None, "", "entry_123"),
        (None, "draft_123", "draft_123"),
        ("practice_123", "draft_123", "practice_123"),
        (None, "", "local_sealed"),
    ])
    def test_session_id_precedence(
        self, root, mock_app_context, mock_pool, tmp_path, monkeypatch,
        explicit_id, draft_id, expected,
    ):
        from src import constants

        monkeypatch.setattr(constants, "TEMP_FOLDER", str(tmp_path))
        scanner = mock_app_context.orchestrator.scanner
        scanner.current_draft_id = draft_id
        scanner.current_transaction_id = "" if expected == "local_sealed" else "entry_123"
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock(),
                draft_id=explicit_id,
            )
            assert studio.session.session_id == expected
            studio.session.save_session()
            assert (tmp_path / f"sealed_{expected}.json").exists()

    def test_list_mode_drag_and_drop(self, root, mock_app_context, mock_pool):
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Start drag
            studio._drag_data = {"name": "Shock", "x": 10, "y": 10, "is_pool": True}

            class MockEvent:
                x_root = 100
                y_root = 100

            # Mock coordinate check
            with (
                patch.object(studio.deck_manager, "winfo_rootx", return_value=50),
                patch.object(studio.deck_manager, "winfo_rooty", return_value=50),
                patch.object(studio.deck_manager, "winfo_width", return_value=200),
                patch.object(studio.deck_manager, "winfo_height", return_value=200),
            ):
                studio._on_list_drag_release(
                    MockEvent(), studio.pool_manager.tree, is_pool=True
                )

            # Shock should be moved from pool to main
            main, sb = studio.session.get_active_deck_lists()
            assert any(c["name"] == "Shock" for c in main)
            assert not any(c["name"] == "Shock" for c in sb)

    def test_canvas_mode_double_click(self, root, mock_app_context, mock_pool):
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Mock canvas identifying the card
            studio.pool_canvas.find_withtag = MagicMock(return_value=[1])
            studio.pool_canvas.gettags = MagicMock(return_value=("cardname_Shock",))

            class MockEvent:
                pass

            studio._on_canvas_double_click(
                MockEvent(), studio.pool_canvas, is_pool=True
            )

            main, sb = studio.session.get_active_deck_lists()
            assert any(c["name"] == "Shock" for c in main)

    def test_create_rename_delete_tabs(self, root, mock_app_context, mock_pool):
        """Verify the Sealed Studio variants can be managed via Notebook headers."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Create
            with patch(
                "src.ui.windows.sealed_studio.simpledialog.askstring",
                return_value="New Deck",
            ):
                studio._create_new_tab()
            assert "New Deck" in studio.session.variants

            # Rename
            with patch(
                "src.ui.windows.sealed_studio.simpledialog.askstring",
                return_value="Renamed Deck",
            ):
                studio._rename_tab()
            assert "Renamed Deck" in studio.session.variants
            assert "New Deck" not in studio.session.variants

            # Delete
            with patch("tkinter.messagebox.askyesno", return_value=True):
                studio._delete_tab()
            assert "Renamed Deck" not in studio.session.variants

    def test_export_to_clipboard(self, root, mock_app_context, mock_pool):
        """Verify export pulls from the active session variant."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )
            # Main deck gets built with 5 Plains and 2 Bears in setup
            studio._export_active_deck()
            assert "Grizzly Bears" in root.clipboard_get()

    @patch("src.ui.windows.sealed_studio.requests.post")
    @patch("src.ui.windows.sealed_studio.open_file")
    def test_export_to_sealeddeck(
        self, mock_open_file, mock_post, root, mock_app_context, mock_pool
    ):
        """Verify pushing a deck to sealeddeck.tech and opening the browser."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Mock successful API response
            mock_response = MagicMock()
            mock_response.status_code = 200
            mock_response.json.return_value = {"url": "https://sealeddeck.tech/123"}
            mock_post.return_value = mock_response

            # Create a fake Thread class that executes the target synchronously
            def sync_thread(target=None, *args, **kwargs):
                mock_instance = MagicMock()
                if target:
                    # When .start() is called, execute the function synchronously
                    mock_instance.start = lambda: target()
                return mock_instance

            # Patch the global threading module directly since the import happens inside the function
            with patch("threading.Thread", side_effect=sync_thread):
                studio._export_to_sealeddeck_tech()
                root.update()

            mock_open_file.assert_called_once_with("https://sealeddeck.tech/123")

    @patch("src.ui.windows.sealed_studio.messagebox")
    @patch("src.ui.windows.sealed_studio.requests.post")
    @patch("src.ui.windows.sealed_studio.open_file")
    def test_export_to_sealeddeck_refuses_unexpected_url(
        self,
        mock_open_file,
        mock_post,
        mock_messagebox,
        root,
        mock_app_context,
        mock_pool,
    ):
        """A response pointing anywhere but sealeddeck.tech is not opened."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            mock_response = MagicMock()
            mock_response.status_code = 200
            mock_response.json.return_value = {"url": r"C:\Windows\System32\calc.exe"}
            mock_post.return_value = mock_response

            def sync_thread(target=None, *args, **kwargs):
                mock_instance = MagicMock()
                if target:
                    mock_instance.start = lambda: target()
                return mock_instance

            with patch("threading.Thread", side_effect=sync_thread):
                studio._export_to_sealeddeck_tech()
                root.update()

            mock_open_file.assert_not_called()
            # Falls back to the clipboard and the usual warning.
            mock_messagebox.showwarning.assert_called_once()
            assert "Grizzly Bears" in root.clipboard_get()

    def test_clear_and_add_all(self, root, mock_app_context, mock_pool):
        """Verify Clear and Add All buttons bulk move cards between arrays."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Clear Deck
            studio._clear_deck()
            main, sb = studio.session.get_active_deck_lists()
            assert len(main) == 0
            assert len(sb) > 0

            # Add All
            studio._add_all_to_deck()
            main, sb = studio.session.get_active_deck_lists()
            assert len(sb) == 0
            assert len(main) > 0

    def test_import_deck_from_clipboard_success(
        self, root, mock_app_context, mock_pool
    ):
        """Verify reading a deck from the clipboard successfully integrates into the Sealed Session."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Mock clipboard with a valid deck (Plains and Grizzly Bears are in the mock_pool)
            root.clipboard_clear()
            root.clipboard_append(
                "Deck\n1 Plains\n2 Grizzly Bears\n\nSideboard\n1 Shock"
            )

            with patch("tkinter.messagebox.showinfo") as mock_info:
                studio._import_deck_from_clipboard()
                mock_info.assert_called_once()

            main, sb = studio.session.get_active_deck_lists()
            names = [c["name"] for c in main]
            assert "Plains" in names
            assert "Grizzly Bears" in names

    def test_import_deck_from_clipboard_invalid(
        self, root, mock_app_context, mock_pool
    ):
        """Verify invalid text on clipboard shows warning without crashing."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            root.clipboard_clear()
            root.clipboard_append("This is just garbage text.")

            with patch("tkinter.messagebox.showwarning") as mock_warn:
                studio._import_deck_from_clipboard()
                mock_warn.assert_called_once()

    def test_on_close_saves_session(self, root, mock_app_context, mock_pool):
        """Verify closing the window persists the draft variants to disk."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            with patch.object(studio.session, "save_session") as mock_save:
                studio._on_close()
                mock_save.assert_called_once()

    def test_on_tab_changed_syncs_notebooks(self, root, mock_app_context, mock_pool):
        """Verify switching variants in the Visual notebook automatically syncs the List notebook."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Setup two variants
            studio.session.create_variant("Build 2")
            studio._refresh_tabs()

            # Mock the visual notebook selection
            studio.notebook_vis.index = MagicMock(return_value=1)
            studio.notebook_vis.tab = MagicMock(return_value=" Build 2 ")

            # Hook into the sync logic
            with patch.object(studio, "_refresh_data") as mock_refresh:
                studio._on_tab_changed_vis(None)

                # Verify state updated
                assert studio.session.active_variant_name == "Build 2"
                mock_refresh.assert_called_once()

    def test_canvas_drag_and_drop_state(self, root, mock_app_context, mock_pool):
        """Verify starting a drag on a card in the visual canvas captures its tags correctly."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            class MockEvent:
                x_root = 100
                y_root = 100

            # Mock canvas item selection
            studio.pool_canvas.find_withtag = MagicMock(return_value=[1])
            studio.pool_canvas.gettags = MagicMock(
                return_value=("card", "cardname_Grizzly Bears", "inst_123_456")
            )

            # 1. Start Drag
            studio._on_canvas_press(MockEvent(), studio.pool_canvas, is_pool=True)

            assert studio._drag_data is not None
            assert studio._drag_data["name"] == "Grizzly Bears"
            assert studio._drag_data["inst"] == "inst_123_456"

            # 2. Motion
            class MotionEvent:
                x_root = 150
                y_root = 150

            studio.pool_canvas.move = MagicMock()
            studio._on_canvas_motion(MotionEvent())

            # Canvas item should be moved
            studio.pool_canvas.move.assert_called_with("inst_123_456", 50, 50)
            assert studio._drag_data["x"] == 150

    def test_add_basic_lands_ui(self, root, mock_app_context, mock_pool):
        """Verify the basic land buttons inject lands into the active variant."""
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, Configuration(), mock_pool, MagicMock()
            )

            # Clear everything
            studio._clear_deck()

            # Click the 'Mountain' button
            studio._add_basic("Mountain")

            main_deck, _ = studio.session.get_active_deck_lists()
            mountains = [c for c in main_deck if c["name"] == "Mountain"]

            assert len(mountains) == 1
            assert mountains[0]["count"] == 1

    def test_update_tables_all_columns_coverage_tags(
        self, root, mock_app_context, mock_pool
    ):
        """Verify that all specific column fields are parsed without KeyErrors in the Sealed Studio list view."""
        config = Configuration()

        # Inject Tags
        mock_pool[1]["tags"] = ["removal"]  # Grizzly Bears

        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, config, mock_pool, MagicMock()
            )

            # Override active fields manually since SealedStudioWindow uses static_columns
            studio.pool_manager.active_fields = [
                "name",
                "count",
                "cmc",
                "types",
                "colors",
                "tags",
                "gihwr",
            ]

            studio.view_mode = "list"
            studio._refresh_data()

            # Find Grizzly Bears row
            tree = studio.pool_manager.tree
            rows = tree.get_children()
            bear_row = next(
                (r for r in rows if "Grizzly Bears" in str(tree.item(r)["values"])),
                None,
            )

            assert bear_row is not None
            vals = tree.item(bear_row)["values"]

            assert "🎯" in str(vals[5]) or "Removal" in str(vals[5])

    def test_tier_list_columns_show_the_ratings(
        self, root, mock_app_context, mock_pool, tmp_path, monkeypatch
    ):
        """Also for a practice pool, when the scanner still has another set's draft
        and so hands out only that set's tier lists."""
        from src import tier_list
        from src.tier_list import Meta, Rating, TierList

        monkeypatch.setattr(tier_list, "TIER_FOLDER", str(tmp_path))
        monkeypatch.setattr(tier_list, "_TIER_CACHE", {"mtime": 0.0, "files": []})
        TierList(meta=Meta(set="TRK"), ratings={"Shock": Rating(rating="B+")}).to_file(
            str(tmp_path / "Tier_TRK_1.txt")
        )
        scanner = mock_app_context.orchestrator.scanner
        scanner.current_draft_id = "test_sealed_tiers"
        scanner.retrieve_tier_data.return_value = {}
        config = Configuration()
        for view in ("sealed_pool_table", "sealed_deck_table"):
            config.settings.column_configs[view] = ["name", "TIER0"]
        with patch("src.ui.windows.sealed_studio.ThreadPoolExecutor"):
            studio = SealedStudioWindow(
                root, mock_app_context, config, mock_pool, MagicMock()
            )
        studio._clear_deck()
        studio._toggle_view()

        def shown(manager):
            tree = manager.tree
            return {tree.set(r, "name"): tree.set(r, "TIER0") for r in tree.get_children()}

        pool = shown(studio.pool_manager)
        assert (pool["Shock"], pool["Grizzly Bears"]) == ("B+", "NA")
        studio._add_all_to_deck()
        assert shown(studio.deck_manager)["Shock"] == "B+"
