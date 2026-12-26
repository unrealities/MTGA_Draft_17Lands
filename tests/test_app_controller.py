import pytest
from unittest.mock import MagicMock, patch
from src.ui.app_controller import AppController


class TestAppController:
    @pytest.fixture
    def mock_app(self):
        app = MagicMock()
        app.root = MagicMock()
        app._initialized = True
        app._loading = False
        app._rebuilding_ui = False

        # Scanner & Orchestrator mocks
        scanner = MagicMock()
        scanner.lock.acquire.return_value = True
        scanner.retrieve_current_limited_event.return_value = ("OTJ", "PremierDraft")
        scanner.retrieve_current_pack_and_pick.return_value = (1, 1)

        mock_metrics = MagicMock()
        mock_metrics.get_metrics.return_value = (55.0, 4.0)
        scanner.retrieve_set_metrics.return_value = mock_metrics

        scanner.retrieve_tier_data.return_value = {}
        scanner.retrieve_taken_cards.return_value = []
        scanner.retrieve_current_pack_cards.return_value = []
        scanner.retrieve_current_missing_cards.return_value = []
        scanner.retrieve_current_picked_cards.return_value = []
        scanner.retrieve_draft_history.return_value = []
        scanner.number_of_players = 8

        orchestrator = MagicMock()
        orchestrator.scanner = scanner
        # Emulate empty queue
        orchestrator.update_queue.empty.return_value = True

        app.orchestrator = orchestrator
        return app

    def test_update_loop_processes_queue(self, mock_app):
        """Verify that the update loop drains the orchestrator's queue and applies UI updates."""
        controller = AppController(mock_app)

        # Inject messages into the mock queue
        import queue

        mock_queue = queue.Queue()
        mock_queue.put({"status": "Scanning Log..."})
        mock_queue.put("REFRESH")
        mock_app.orchestrator.update_queue = mock_queue

        # Temporarily disable the recursive `after` call to prevent infinite loops
        mock_app.root.after = MagicMock()

        with patch.object(controller, "refresh_ui_data") as mock_refresh:
            controller.update_loop()

            # Verify the status variable was updated
            mock_app.vars["status_text"].set.assert_any_call("Scanning Log...")

            # Verify a full UI refresh was triggered by the "REFRESH" signal
            mock_refresh.assert_called_once()

            # Verify the loop scheduled itself again
            mock_app.root.after.assert_called_once()

    def test_force_reload_triggers_deep_scan(self, mock_app):
        """Verify the Reload button aggressively wipes state and requests a full scan."""
        controller = AppController(mock_app)
        controller.force_reload()

        mock_app.vars["status_text"].set.assert_called_with("Deep Scanning Log...")
        mock_app.orchestrator.scanner.clear_draft.assert_called_with(True)
        mock_app.orchestrator.trigger_full_scan.assert_called_once()

    @patch("src.ui.app_controller.AppUpdate")
    @patch("src.ui.app_controller.threading.Thread")
    def test_check_background_updates(self, mock_thread, mock_updater_cls, mock_app):
        """Verify background updates fire asynchronously and report to the UI."""
        controller = AppController(mock_app)

        # Mocks
        mock_instance = mock_updater_cls.return_value
        mock_instance.retrieve_file_version.return_value = ("99.99", "url")

        # Execute background check (triggers thread and notifications)
        controller.check_background_updates()

        mock_app.notifications.check_dataset.assert_called_once()
        mock_thread.assert_called_once()

    @patch("src.ui.app_controller.AppUpdate")
    @patch("src.ui.app_controller.threading.Thread")
    def test_update_callback_uses_real_menu_interface(self, thread, updater, mock_app):
        from src.ui.menu_bar import AppMenuBar
        menu = AppMenuBar.__new__(AppMenuBar)
        menu.root = mock_app.root
        mock_app.menu_bar = menu
        updater.return_value.retrieve_file_version.return_value = ("99.99", "ignored")
        controller = AppController(mock_app)
        controller.check_background_updates()
        thread.call_args.kwargs["target"]()
        callback = mock_app.root.after.call_args.args[1]
        with patch("src.ui.menu_bar.messagebox.askyesno", return_value=False) as prompt:
            callback()
        prompt.assert_called_once()

    def test_on_dataset_update_clears_cache(self, mock_app):
        """Verify loading a new dataset invalidates the mathematical cache."""
        controller = AppController(mock_app)

        mock_app.configuration.card_data.latest_dataset = "M10_Data.json"

        with patch("os.path.exists", return_value=True):
            with patch("src.card_logic.clear_deck_cache") as mock_clear:
                with patch.object(controller, "refresh_ui_data") as mock_refresh:
                    controller.on_dataset_update()

                    # Should have reset the cache, requested math update, and triggered UI refresh
                    mock_clear.assert_called_once()
                    mock_app.orchestrator.request_math_update.assert_called_once()
                    mock_refresh.assert_called_once()

    def test_refresh_ui_data_skips_if_locked(self, mock_app):
        """Verify the UI skips rendering if the background thread holds the scanner lock."""
        controller = AppController(mock_app)

        # Simulate background thread currently writing data
        mock_app.orchestrator.scanner.lock.acquire.return_value = False

        # Capture the after() call
        mock_app.root.after = MagicMock()

        controller.refresh_ui_data()

        # It should NOT have accessed any scanner data
        mock_app.orchestrator.scanner.retrieve_current_limited_event.assert_not_called()

        # It SHOULD have rescheduled itself to try again in 100ms
        mock_app.root.after.assert_called_once_with(100, controller.refresh_ui_data)

    def test_missing_dataset_notice_survives_refresh(self, mock_app):
        scanner = mock_app.orchestrator.scanner
        scanner.retrieve_current_limited_event.return_value = ("DOM", "PremierDraft")
        scanner.retrieve_current_pack_and_pick.return_value = (0, 0)
        scanner.set_data._dataset = None
        mock_app.overlay_window = None
        mock_app.configuration.settings.advisor_enabled = False
        with patch("src.ui.app_controller.filter_options", return_value=["All Decks"]), patch(
            "src.ui.app_controller.get_deck_metrics"
        ):
            AppController(mock_app).refresh_ui_data()
        mock_app.vars["status_text"].set.assert_called_with("Download DOM in Datasets")

    @pytest.mark.parametrize("enabled", [True, False])
    def test_refresh_ui_data_respects_advisor_toggle(self, mock_app, enabled):
        """With the Advisor turned off, no recommendations are computed or shown."""
        mock_app.configuration.settings.advisor_enabled = enabled
        mock_app.overlay_window = None
        controller = AppController(mock_app)

        with patch("src.ui.app_controller.DraftAdvisor") as mock_advisor, patch(
            "src.ui.app_controller.filter_options", return_value=["All Decks"]
        ), patch("src.ui.app_controller.get_deck_metrics"):
            mock_advisor.return_value.evaluate_pack.return_value = ["rec"]
            controller.refresh_ui_data()

        assert mock_advisor.called is enabled
        expected = ["rec"] if enabled else []
        mock_app.dashboard.update_recommendations.assert_called_once_with(expected)

    @pytest.mark.parametrize("cards_per_pick,number_of_players", [(1, 8), (2, 4), (1, 6)])
    def test_refresh_ui_data_tells_the_advisor_cards_per_pick(
        self, mock_app, cards_per_pick, number_of_players
    ):
        """Pick-Two drafts take two cards a pick, and the advisor is told so."""
        mock_app.configuration.settings.advisor_enabled = True
        mock_app.overlay_window = None
        mock_app.orchestrator.scanner.cards_per_pick = cards_per_pick
        mock_app.orchestrator.scanner.number_of_players = number_of_players
        controller = AppController(mock_app)

        with patch("src.ui.app_controller.DraftAdvisor") as mock_advisor, patch(
            "src.ui.app_controller.filter_options", return_value=["All Decks"]
        ), patch("src.ui.app_controller.get_deck_metrics"):
            mock_advisor.return_value.evaluate_pack.return_value = []
            controller.refresh_ui_data()

        mock_advisor.return_value.evaluate_pack.assert_called_once_with(
            [], 1, current_pack=1, cards_per_pick=cards_per_pick,
            number_of_players=number_of_players,
        )

    def test_deep_sync_keeps_the_draft_status(self, mock_app):
        """The status already says "Pack 1 Pick 1" or which dataset is missing."""
        AppController(mock_app).execute_deep_sync()
        mock_app.vars["status_text"].set.assert_not_called()
