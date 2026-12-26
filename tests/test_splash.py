# tests/test_splash_robust.py
import pytest
import tkinter
import time
from unittest.mock import MagicMock, patch
from src.ui.windows.splash import SplashWindow
from src.ui.styles import Theme


class TestSplashWindow:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        # Initialize the theme engine so Style.get_instance() is valid
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    def test_splash_completes_task_and_triggers_callback(self, root):
        """Verify that the result of the task is correctly passed to on_complete."""

        def mock_task(progress_cb):
            progress_cb("working")
            return {"data": 123}

        completion_result = []

        def on_done(result, splash_inst):
            completion_result.append(result)
            splash_inst.close()

        with patch("tkinter.Toplevel.wm_overrideredirect"):
            splash = SplashWindow(root, mock_task, on_done)

            # Allow the queue loop to pump
            for _ in range(20):
                root.update()
                if completion_result:
                    break
                time.sleep(0.05)

            assert len(completion_result) == 1
            assert completion_result[0]["data"] == 123
            # Case insensitive check as the splash forces upper
            assert splash.status_var.get().upper() == "WORKING"

    @pytest.mark.parametrize("fails_in", ["task", "on_complete"])
    def test_startup_failure_closes_splash_then_reports_and_exits(
        self, root, fails_in
    ):
        """The splash is topmost, so it must be gone before the message opens."""

        def fail(*args):
            raise RuntimeError("Database Locked")

        task = fail if fails_in == "task" else MagicMock()
        on_complete = fail if fails_in == "on_complete" else MagicMock()
        steps = []

        with (
            patch("tkinter.Toplevel.wm_overrideredirect"),
            patch.object(SplashWindow, "close", lambda self: steps.append("close")),
            patch(
                "tkinter.messagebox.showerror",
                side_effect=lambda *args: steps.append("message"),
            ) as mock_err,
            patch.object(root, "destroy", side_effect=lambda: steps.append("exit")),
        ):
            SplashWindow(root, task, on_complete)

            for _ in range(20):
                root.update()
                if steps:
                    break
                time.sleep(0.05)

        assert steps == ["close", "message", "exit"]
        assert "Database Locked" in mock_err.call_args[0][1]
