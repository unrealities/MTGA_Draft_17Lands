import pytest
import tkinter
from unittest.mock import MagicMock, patch
from src.ui.app_layout import AppLayoutManager
from src.configuration import Configuration
from src.ui.styles import Theme


class TestAppLayoutManager:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    @pytest.fixture
    def mock_app(self, root):
        app = MagicMock()
        app.root = root
        app.configuration = Configuration()

        # Mock sub-components
        app.interactions = MagicMock()
        app.orchestrator = MagicMock()
        return app

    def test_build_layout_initialization(self, mock_app):
        """Verify the layout manager constructs the core UI shell without crashing."""
        layout = AppLayoutManager(mock_app)
        layout.build()

        # Verify containers exist
        assert layout.main_container is not None
        assert layout.splitter is not None
        assert layout.notebook is not None
        assert layout.dashboard is not None

        # Verify panels are injected into the notebook
        assert len(layout.notebook.tabs()) == 6

    def test_export_uses_selected_build_for_auto_optimize(self, mock_app):
        from src.advisor.deck_builder import BuildContext

        layout = AppLayoutManager(mock_app)
        layout.build()
        suggest, custom = layout.panel_suggest, layout.panel_custom
        context = BuildContext(("G", "R", "B"), ("B",), 42)
        deck = [
            {"name": "Hybrid", "count": 12, "mana_cost": "{G/U}",
             "types": ["Creature"]},
            {"name": "Burn", "count": 10, "mana_cost": "{R}", "types": ["Instant"]},
            {"name": "Splash", "count": 1, "mana_cost": "{B}", "types": ["Creature"]},
            {"name": "Mountain", "count": 17, "types": ["Land"]},
        ]
        suggest.suggestions = {
            "Splash": {"deck_cards": deck, "build_context": context}
        }
        suggest._on_deck_selection_change("Splash")
        suggest.btn_export_builder.invoke()
        with patch.object(custom, "after"), patch(
            "src.card_logic.optimize_deck", return_value=(deck, [], {}, "")
        ) as optimize:
            custom._run_auto_optimize_task(custom.deck)

        # The imported build pays the hybrid with green even without solid green pips.
        assert optimize.call_args.args[2:4] == ("RG", ["G", "R", "B"])
        assert optimize.call_args.kwargs["build_context"] == context
        # Auto Lands pays them the same way: Forests, no Islands.
        assert custom.deck.stats().color_pips["G"] == 12
        custom.sim_executor = MagicMock()
        custom._apply_auto_lands()
        basics = {
            c["name"]: c["count"] for c in custom.deck.main if "Land" in c["types"]
        }
        assert "Island" not in basics
        assert basics["Forest"] >= basics["Mountain"] > basics["Swamp"] >= 1
        custom._clear_deck()
        assert custom.deck.build_context is None

    def test_toggle_tabs_visibility(self, mock_app):
        """Verify that clicking 'Hide Tabs' collapses the lower pane correctly."""
        layout = AppLayoutManager(mock_app)
        layout.build()

        assert layout.tabs_visible is True

        # Hide tabs
        layout.toggle_tabs()
        assert layout.tabs_visible is False
        assert "Show Tabs" in layout.btn_toggle_tabs.cget("text")

        # Show tabs again
        layout.toggle_tabs()
        assert layout.tabs_visible is True
        assert "Hide Tabs" in layout.btn_toggle_tabs.cget("text")

    def test_ensure_tabs_visible(self, mock_app):
        """Verify the defensive method guarantees tabs are shown."""
        layout = AppLayoutManager(mock_app)
        layout.build()

        layout.toggle_tabs()  # Hide them
        assert layout.tabs_visible is False

        layout.ensure_tabs_visible()  # Force them back
        assert layout.tabs_visible is True

    @patch("src.ui.app_layout.Theme.scaled_val", side_effect=lambda x: x)
    def test_save_and_restore_window_state(self, mock_scale, mock_app):
        """Verify custom geometries and sash positions are saved and restored."""
        layout = AppLayoutManager(mock_app)
        layout.build()

        # Mock the Tkinter state to pretend the window is fully visible and resized
        mock_app.root.state = MagicMock(return_value="normal")
        mock_app.root.geometry = MagicMock(return_value="1400x900+10+10")
        layout.splitter.sashpos = MagicMock(return_value=600)

        # Simulate saving
        layout.save_window_state()
        assert "1400x900" in mock_app.configuration.settings.main_window_geometry
        assert mock_app.configuration.settings.paned_window_sash == 600

        # Simulate restoring state on a fresh boot
        with patch.object(mock_app.root, "after") as mock_after:
            layout.restore_window_state()

            # The geometry should be applied immediately
            assert "1400x900" in mock_app.root.geometry()

            # The sash restoration is deferred via `after` to allow Tkinter to render.
            # We assert that `after` was called with the apply_sashes function.
            assert mock_after.call_count >= 2

            # Extract and execute the delayed function manually to test it
            apply_func = mock_after.call_args_list[0][0][1]
            layout.splitter.sashpos = MagicMock()
            apply_func()
            layout.splitter.sashpos.assert_called_with(0, 600)

    def test_closing_with_hidden_pack_preserves_the_saved_divider(self, mock_app):
        layout = AppLayoutManager(mock_app)
        layout.build()
        mock_app.configuration.settings.dashboard_sash = 650
        splitter = layout.dashboard.h_splitter
        with (
            patch.object(splitter, "winfo_ismapped", return_value=False) as mapped,
            patch.object(splitter, "sashpos", return_value=0) as sashpos,
        ):
            layout.save_window_state()
            sashpos.assert_not_called()
            assert mock_app.configuration.settings.dashboard_sash == 650

            mapped.return_value = True
            layout.save_window_state()
            assert mock_app.configuration.settings.dashboard_sash == 650

            sashpos.return_value = 440
            layout.save_window_state()
            assert mock_app.configuration.settings.dashboard_sash == 440

    def test_session_info_updates_cleanly(self, mock_app):
        """Verify the bottom metadata text updates correctly and handles None."""
        layout = AppLayoutManager(mock_app)
        layout.build()

        layout.update_session_info("PremierDraft_OTJ", "uuid-1234", "10:00:00")
        text = layout.lbl_session_info.cget("text")

        assert "PremierDraft_OTJ" in text
        assert "uuid-1234" in text
        assert "10:00:00" in text

        # Test handling of missing data
        layout.update_session_info(None, None, None)
        assert layout.lbl_session_info.cget("text") == ""
