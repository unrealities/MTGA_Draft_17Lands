"""
tests/test_dashboard.py
Senior-level unit testing for the Live Dashboard component.
Fixed: Populated mock results with sufficient column counts to match
configured active_fields, preventing IndexError in sorting logic.
"""

import pytest
import tkinter
from unittest.mock import MagicMock, patch
from src.ui.dashboard import DashboardFrame
from src.configuration import Configuration, Settings
from src import constants


class TestDashboardFrame:
    @pytest.fixture
    def root(self):
        """Headless Tkinter context."""
        root = tkinter.Tk()
        yield root
        root.destroy()

    @pytest.fixture
    def mock_config(self):
        """Standard configuration with specific column settings for testing."""
        config = Configuration()
        # Updated to use new column_configs dictionary
        config.settings.column_configs["pack_table"] = [
            constants.DATA_FIELD_NAME,
            constants.DATA_FIELD_GIHWR,
            constants.DATA_FIELD_ALSA,
            constants.DATA_FIELD_DISABLED,
        ]
        return config

    def test_initialization_columns(self, root, mock_config):
        """
        Verify that the dashboard builds its tables with the specific
        columns requested in the Configuration.
        """
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )

        # Access the underlying Treeview of the Pack table via its manager
        # DashboardFrame -> DynamicTreeviewManager -> ModernTreeview
        # We access the manager instance stored in the dashboard
        pack_tree = dashboard.pack_manager.tree

        columns = list(pack_tree["columns"])
        assert "name" in columns
        assert "gihwr" in columns
        assert "alsa" in columns
        assert "ata" not in columns

    def test_update_pack_data_rendering(self, root, mock_config):
        """Verify data injection into the Treeview."""
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        pack_tree = dashboard.pack_manager.tree

        # Results match the 3 active columns (Name, GIHWR, ALSA)
        mock_processed_cards = [
            {"results": ["Bolt", "55.5", "1.2"], "tag": "bw_odd", "sort_key": 55.5},
            {
                "results": ["Counterspell", "52.0", "2.5"],
                "tag": "bw_even",
                "sort_key": 52.0,
            },
        ]

        # We patch update_pack_data's internal logic, or test the logic that prepares data
        # Actually, update_pack_data calls CardResult internally? No, the refactored code
        # inside update_pack_data does the processing directly using tree.active_fields.

        # Let's test update_pack_data with raw card objects
        cards = [
            {
                constants.DATA_FIELD_NAME: "Bolt",
                "deck_colors": {"All Decks": {"gihwr": 55.5, "alsa": 1.2}},
            },
            {
                constants.DATA_FIELD_NAME: "Counterspell",
                "deck_colors": {"All Decks": {"gihwr": 52.0, "alsa": 2.5}},
            },
        ]

        dashboard.update_pack_data(
            cards=cards,
            colors=[],
            metrics=MagicMock(),
            tier_data={},
            current_pick=1,
            picked_cards=[],
        )

        rows = pack_tree.get_children()
        assert len(rows) == 2
        # Index 0 is Name
        assert pack_tree.item(rows[0])["values"][0] == "Bolt"

    def test_zebra_striping_logic(self, root, mock_config):
        """Verify alternating bw_odd/bw_even tags."""
        mock_config.settings.card_colors_enabled = False
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        pack_tree = dashboard.pack_manager.tree

        cards = [
            {constants.DATA_FIELD_NAME: "C1"},
            {constants.DATA_FIELD_NAME: "C2"},
            {constants.DATA_FIELD_NAME: "C3"},
        ]

        dashboard.update_pack_data(cards, [], None, {}, 1, picked_cards=[])

        rows = pack_tree.get_children()
        # Row 1 (Index 0) is Odd
        assert "bw_odd" in pack_tree.item(rows[0], "tags")
        assert "bw_even" in pack_tree.item(rows[1], "tags")
        assert "bw_odd" in pack_tree.item(rows[2], "tags")

    def test_card_color_highlighting(self, root, mock_config):
        """Verify color tags (red_card, etc.) work correctly."""
        mock_config.settings.card_colors_enabled = True
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        pack_tree = dashboard.pack_manager.tree

        cards = [
            {
                constants.DATA_FIELD_NAME: "Fireball",
                constants.DATA_FIELD_MANA_COST: "{R}",
            }
        ]

        dashboard.update_pack_data(cards, [], None, {}, 1, picked_cards=[])

        rows = pack_tree.get_children()
        tags = pack_tree.item(rows[0], "tags")
        assert "red_card" in tags

    def test_signals_table_population(self, root, mock_config):
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        mock_scores = {"W": 10.5, "U": 25.0, "B": 5.0}
        dashboard.update_signals(mock_scores)

        # SignalMeter stores scores in .scores attribute
        assert dashboard.signal_meter.scores["U"] == 25.0
        assert dashboard.signal_meter.scores["W"] == 10.5

    def test_stats_curve_population(self, root, mock_config):
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        mock_distribution = [2, 5, 10, 3, 1, 0, 0]
        dashboard.update_stats(mock_distribution)

        # ManaCurvePlot stores current distribution in .current
        assert dashboard.curve_plot.current == mock_distribution

    def test_card_selection_callback(self, root, mock_config, tmp_path, monkeypatch):
        """Verify that clicking a row in the pack table triggers the callback."""
        monkeypatch.setattr(constants, "SETS_FOLDER", str(tmp_path))
        (tmp_path / "TST_PremierDraft_All_Data.json").write_text("{}")
        # The callback test does not need the sidebar's delayed sash layout.
        mock_config.settings.collapsible_states["sidebar_panel"] = False
        mock_callback = MagicMock()
        window = tkinter.Toplevel(root)
        window.withdraw()
        window.geometry("1200x800")
        try:
            dashboard = DashboardFrame(
                window, mock_config, mock_callback, MagicMock(), MagicMock()
            )
            pack_tree = dashboard.pack_manager.tree
            dashboard.pack(fill="both", expand=True)
            dashboard.update_pack_data(
                [{constants.DATA_FIELD_NAME: "Test Card"}], [], None, {}, 1,
                picked_cards=[],
            )
            row = pack_tree.get_children()[0]

            # Map an active draft in its own window before generating a click.
            window.deiconify()
            window.update()
            pack_tree.see(row)
            window.update_idletasks()
            bounds = pack_tree.bbox(row)
            assert bounds, "The active pack row must be visible before clicking it"
            x, y, width, height = bounds
            pack_tree.selection_set(row)
            pack_tree.event_generate(
                "<ButtonRelease-1>", x=x + width // 2, y=y + height // 2
            )
            window.update()

            mock_callback.assert_called_once()
            event, tree, source = mock_callback.call_args.args
            assert event.widget is pack_tree
            assert tree is pack_tree
            assert source == "pack"
            assert pack_tree.selection() == (row,)
        finally:
            window.destroy()

    def test_empty_data_resilience(self, root, mock_config):
        """Verify dashboard doesn't crash when passed empty card lists."""
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        try:
            dashboard.update_pack_data([], [], None, {}, 1, picked_cards=[])
            dashboard.update_signals({})
            dashboard.update_stats([])
        except Exception as e:
            pytest.fail(f"DashboardFrame crashed on empty data: {e}")

    def test_curve_plot_all_zeroes(self, root, mock_config):
        """Verify the curve plot handles a completely empty deck without dividing by zero."""
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )

        empty_distribution = [0, 0, 0, 0, 0, 0, 0]

        try:
            dashboard.update_stats(empty_distribution)
        except ZeroDivisionError:
            pytest.fail("ManaCurvePlot crashed on empty distribution.")

    def test_type_pie_chart_all_zeroes(self, root, mock_config):
        """Verify the type pie chart handles a completely empty deck without dividing by zero."""
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )

        # Emulate no cards taken
        try:
            dashboard.update_deck_balance([])
        except ZeroDivisionError:
            pytest.fail("TypePieChart crashed on empty deck.")

    def test_sidebar_drag_persistence(self, root, mock_config):
        """Verify dragging the sidebar sash saves the position to the configuration."""
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )

        # Mock sashpos to return 500 since headless Tkinter hasn't drawn the window to calculate real geometry
        dashboard.h_splitter.winfo_ismapped = MagicMock(return_value=True)
        dashboard.h_splitter.sashpos = MagicMock(return_value=500)

        # Trigger the event
        dashboard._on_sash_drag_end(MagicMock())

        assert mock_config.settings.dashboard_sash == 500

    def test_advisor_panel_follows_toggle(self, root, mock_config):
        """The Advisor panel is hidden when off and restored above Open Lanes."""
        mock_config.settings.advisor_enabled = False
        dashboard = DashboardFrame(
            root, mock_config, MagicMock(), MagicMock(), MagicMock()
        )
        assert dashboard.advisor_panel.winfo_manager() == ""

        dashboard.set_advisor_visible(True)
        assert dashboard.advisor_panel.winfo_manager() == "pack"
        siblings = dashboard.sidebar_container.pack_slaves()
        assert siblings.index(dashboard.advisor_panel) < siblings.index(
            dashboard.signal_container
        )


class TestDashboardStartup:
    @pytest.fixture
    def dashboard(self):
        config = Configuration()
        config.settings.dashboard_sash = 800
        return DashboardFrame(
            tkinter.Tk(), config, MagicMock(), MagicMock(), MagicMock()
        )

    def test_sash_is_restored_once_the_splitter_is_wide_enough(self, dashboard):
        """Set on a 1 px wide splitter, the sash clamps to 0 and hides the pack."""
        splitter = dashboard.h_splitter
        with (
            patch.object(splitter, "winfo_width", return_value=1) as width,
            patch.object(splitter, "sashpos") as sashpos,
            patch.object(dashboard, "after_idle", side_effect=lambda f: f()),
        ):
            dashboard.restore_sash()
            sashpos.assert_not_called()

            width.return_value = 600
            dashboard._on_splitter_resize(MagicMock())
            assert 50 < sashpos.call_args.args[1] < 600

            width.return_value = 1400
            dashboard._on_splitter_resize(MagicMock())
            sashpos.assert_called_with(0, 800)

            # Later resizes leave the sash alone.
            sashpos.reset_mock()
            dashboard._on_splitter_resize(MagicMock())
            sashpos.assert_not_called()

    def test_zero_saved_on_the_waiting_page_does_not_hide_the_pack(self, dashboard):
        dashboard.configuration.settings.dashboard_sash = 0
        splitter = dashboard.h_splitter
        with (
            patch.object(splitter, "winfo_width", return_value=584) as width,
            patch.object(splitter, "sashpos") as sashpos,
        ):
            dashboard.restore_sash()
            assert 50 < sashpos.call_args.args[1] < 584
            assert dashboard._sash_pending
            width.return_value = 1400
            dashboard.restore_sash()
            sashpos.assert_called_with(0, 800)
            assert not dashboard._sash_pending

    def test_dragging_the_sash_ends_the_restore(self, dashboard):
        with (
            patch.object(dashboard.h_splitter, "winfo_ismapped", return_value=True),
            patch.object(dashboard.h_splitter, "sashpos", return_value=300),
            patch.object(dashboard, "after_idle") as after_idle,
        ):
            assert dashboard._sash_pending
            dashboard._on_sash_drag_end(MagicMock())
            dashboard._on_splitter_resize(MagicMock())
        assert dashboard.configuration.settings.dashboard_sash == 300
        after_idle.assert_not_called()

    def test_welcome_page_shows_without_datasets(self, dashboard, tmp_path, monkeypatch):
        monkeypatch.setattr(constants, "SETS_FOLDER", str(tmp_path))
        dashboard._update_dashboard_state()
        assert dashboard.no_data_frame.winfo_manager() == "grid"
        assert not dashboard.waiting_frame.winfo_manager()

        (tmp_path / f"OTJ_PremierDraft_All_{constants.SET_FILE_SUFFIX}").touch()
        dashboard._update_dashboard_state()
        assert not dashboard.no_data_frame.winfo_manager()
        assert dashboard.waiting_frame.winfo_manager() == "grid"
