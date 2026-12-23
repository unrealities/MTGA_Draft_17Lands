"""
tests/test_ui_components.py
Thorough UI component testing.
Verified: Sorting Toggle, Coordinate Safety, Alphabetical Wrap-around, and Zebra Integrity.
"""

import pytest
import time
import tkinter
from unittest.mock import patch, MagicMock
from src.ui.components import (
    AutocompleteEntry,
    ModernTreeview,
    identify_safe_coordinates,
)
from src.ui.styles import Theme
from src import constants
from src.ui.components import DynamicTreeviewManager
from src.configuration import Configuration


class TestUIComponents:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    def test_safe_coordinate_calculation(self, root):
        """Verify identify_safe_coordinates prevents monitor bleed-off and supports negative multi-monitor setups."""
        sw, sh = 1920, 1080
        ww, wh = 300, 400
        with pytest.MonkeyPatch.context() as m:
            m.setattr(root, "winfo_screenwidth", lambda: sw)
            m.setattr(root, "winfo_screenheight", lambda: sh)
            m.setattr(root, "winfo_pointerx", lambda: 1800)
            m.setattr(root, "winfo_pointery", lambda: 1000)
            x, y = identify_safe_coordinates(root, ww, wh, 10, 10)
            assert x + ww <= sw
            assert y + wh <= sh

            # Test Negative Monitor
            m.setattr(root, "winfo_pointerx", lambda: -1000)
            m.setattr(root, "winfo_pointery", lambda: -500)
            nx, ny = identify_safe_coordinates(root, ww, wh, 10, 10)
            assert nx < 0
            assert ny < 0

    def test_autocomplete_prefix_filtering(self, root):
        """Verify typing 'A' only hits relevant cards."""
        data = ["Aven", "Apprentice", "Birds of Paradise"]
        entry = AutocompleteEntry(root, completion_list=data)
        entry.insert(0, "A")

        class KeyEvent:
            keysym = "a"

        entry._on_key_release(KeyEvent())
        assert len(entry.hits) == 2
        assert "Birds of Paradise" not in entry.hits

    def test_autocomplete_cycling_and_wrap(self, root):
        """Verify full wrap-around keyboard cycling."""
        # Sorted: Apprentice, Archer, Aven
        data = ["Aven", "Apprentice", "Archer"]
        entry = AutocompleteEntry(root, completion_list=data)
        entry.insert(0, "A")

        class KeyEvent:
            keysym = "a"

        entry._on_key_release(KeyEvent())

        assert entry.get() == "Apprentice"

        class DownEvent:
            keysym = "Down"

        entry._on_key_release(DownEvent())
        assert entry.get() == "Archer"

        entry._on_key_release(DownEvent())
        assert entry.get() == "Aven"

        entry._on_key_release(DownEvent())
        assert entry.get() == "Apprentice"  # Cycle wrapped correctly

    def test_treeview_sorting_mtg_ranks_descending(self, root):
        """Verify the 1st click on 'Grade' shows best cards (A+) first."""
        cols = ["Card", "Grade"]
        tree = ModernTreeview(root, columns=cols)

        tree.insert("", "end", values=("Mediocre", "C+"))
        tree.insert("", "end", values=("Bomb", "A+"))
        tree.insert("", "end", values=("Trash", "F"))

        # 1. First click: reverse becomes True (Descending)
        # 2. Priority Collation: Numbers (Ranks) win over Strings
        # 3. field_process_sort: A+(14), C+(8), F(2)
        tree._handle_sort("Grade")

        results = [tree.item(k)["values"][1] for k in tree.get_children()]
        assert results == ["A+", "C+", "F"]

    def test_treeview_sorting_na_handling(self, root):
        """Verify that 'NA' or empty strings always sink to the bottom in descending sort."""
        cols = ["Val"]
        tree = ModernTreeview(root, columns=cols)
        tree.insert("", "end", values=("50.0",))
        tree.insert("", "end", values=("NA",))
        tree.insert("", "end", values=("99.0",))

        # Click 1: Descending
        tree._handle_sort("Val")
        results = [tree.item(k)["values"][0] for k in tree.get_children()]
        # 99 and 50 are Priority 1, NA is Priority 0.
        assert results == ["99.0", "50.0", "NA"]

    def test_treeview_sorting_toggle_logic(self, root):
        """Verify clicking twice reverses the sort order."""
        cols = ["Val"]
        tree = ModernTreeview(root, columns=cols)
        tree.insert("", "end", values=("10.0",))
        tree.insert("", "end", values=("50.0",))

        # Click 1: Descending
        tree._handle_sort("Val")
        assert tree.item(tree.get_children()[0])["values"][0] == "50.0"

        # Click 2: Ascending
        tree._handle_sort("Val")
        assert tree.item(tree.get_children()[0])["values"][0] == "10.0"

    def test_treeview_zebra_striping_persistence(self, root):
        """Verify stripes follow visible index after sort."""
        cols = ["Val"]
        tree = ModernTreeview(root, columns=cols)
        tree.insert("", "end", values=("Z",))  # Row 0
        tree.insert("", "end", values=("A",))  # Row 1

        # Sort so 'A' is at top (Ascending)
        tree._handle_sort("Val")  # Toggle to Desc
        tree._handle_sort("Val")  # Toggle to Asc

        children = tree.get_children()
        assert "bw_odd" in tree.item(children[0], "tags")  # A is now row 0
        assert "bw_even" in tree.item(children[1], "tags")  # Z is now row 1

    def _run_pulse(self, tree, max_frames=100):
        """Play the pending animation without waiting; return its background colors."""
        frames = []
        while tree._pulse_job is not None and len(frames) < max_frames:
            tree.after_cancel(tree._pulse_job)
            tree._animate_picked_row()
            frames.append(str(tree.tag_configure("picked", "background")))
        return frames

    def test_treeview_without_picked_row_runs_no_timer(self, root):
        tree = ModernTreeview(root, columns=["Val"])
        tree.insert("", "end", values=("A",), tags=("bw_odd",))
        tree.insert("", "end", values=("B",))

        assert tree._pulse_job is None

    def test_treeview_picked_row_animation_ends_on_the_normal_color(self, root):
        tree = ModernTreeview(root, columns=["Val"])
        normal = str(tree.tag_configure("picked", "background"))
        tree.insert("", "end", values=("A",), tags=("picked",))

        frames = self._run_pulse(tree)

        assert len(frames) == 15
        assert len(set(frames)) > 1
        assert frames[-1] == normal
        assert tree._pulse_job is None

    def test_treeview_new_picked_row_restarts_the_animation(self, root):
        tree = ModernTreeview(root, columns=["Val"])
        tree.insert("", "end", values=("A",), tags=("picked",))
        tree.after_cancel(tree._pulse_job)
        tree._animate_picked_row()

        tree.delete(*tree.get_children())
        tree.insert("", "end", values=("B",), tags=("picked",))

        assert len(self._run_pulse(tree)) == 15

    def test_autocomplete_empty_list_safety(self, root):
        """Ensure no DivisionByZero or index errors if hits is empty."""
        entry = AutocompleteEntry(root, completion_list=[])
        entry.insert(0, "Z")

        class KeyEvent:
            keysym = "z"

        entry._on_key_release(KeyEvent())
        assert not entry.hits

    @patch("src.configuration.write_configuration")
    def test_dynamic_treeview_column_management(self, mock_write, root):
        config = Configuration()
        config.settings.column_configs["test_view"] = ["name", "gihwr"]

        manager = DynamicTreeviewManager(root, "test_view", config, lambda: None)

        # 1. Test Add Column
        manager._add_column("alsa")
        assert "alsa" in manager.active_fields
        assert "alsa" in config.settings.column_configs["test_view"]
        mock_write.assert_called()

        # 2. Test Remove Column
        manager._remove_column_by_name("gihwr")
        assert "gihwr" not in manager.active_fields
        assert "gihwr" not in config.settings.column_configs["test_view"]

        # 3. Test Reset Defaults
        manager._reset_defaults()
        assert manager.active_fields == ["name", "value", "gihwr"]

    @patch("src.configuration.write_configuration")
    def test_dynamic_treeview_scrollbar_toggle_keeps_width(self, mock_write, root):
        """Regression for #172: showing or hiding the scrollbar must not resize
        the table. A width change re-stretches the columns, which can flip the
        scrollbar again and loop until the app stops responding."""

        def settle(ms=300):
            # Outlast AutoScrollbar's 50 ms debounce.
            end = time.monotonic() + ms / 1000
            while time.monotonic() < end:
                window.update()

        def fill():
            for i in range(40):
                manager.tree.insert("", "end", values=(f"Card {i}", "55.0"))

        window = tkinter.Toplevel(root)
        window.geometry("420x220+40+40")
        config = Configuration()
        config.settings.column_configs["test_view"] = ["name", "gihwr"]
        manager = DynamicTreeviewManager(window, "test_view", config, lambda: None)
        manager.pack(fill="both", expand=True)
        scrollbar = manager._scrollbar
        try:
            assert manager.columnconfigure(1, "minsize") == scrollbar.winfo_reqwidth()
            fill()
            settle()
            assert scrollbar.winfo_ismapped()
            tree_width = manager.tree.winfo_width()
            requested_width = manager.winfo_reqwidth()

            manager.tree.delete(*manager.tree.get_children())
            settle()
            assert not scrollbar.winfo_ismapped()
            assert manager.tree.winfo_width() == tree_width
            assert manager.winfo_reqwidth() == requested_width

            fill()
            settle()
            assert scrollbar.winfo_ismapped()
            assert manager.tree.winfo_width() == tree_width
            assert manager.winfo_reqwidth() == requested_width

            # With content unchanged, the scrollbar must stay put.
            toggles = []
            original_update = scrollbar._update_mapping

            def counting_update():
                toggles.append(scrollbar._needed)
                original_update()

            scrollbar._update_mapping = counting_update
            settle()
            assert toggles == []
        finally:
            window.destroy()

    def test_collapsible_frame_toggle(self, root):
        """Verify the CollapsibleFrame correctly expands and collapses its content."""
        from src.ui.components import CollapsibleFrame

        config = Configuration()
        frame = CollapsibleFrame(
            root,
            title="TEST",
            expanded=True,
            configuration=config,
            setting_key="test_panel",
        )

        # Starts expanded
        assert frame.expanded is True
        assert frame.content_frame.winfo_manager() != ""

        # Toggle to hide
        frame.toggle()
        assert frame.expanded is False
        assert (
            frame.content_frame.winfo_manager() == ""
        )  # pack_forget() removes the geometry manager
        assert config.settings.collapsible_states["test_panel"] is False

    def test_card_pile_rendering(self, root):
        """Verify the visual CardPile successfully parses card objects into UI rectangles."""
        from src.ui.components import CardPile
        from unittest.mock import MagicMock

        mock_app = MagicMock()
        pile = CardPile(root, "CMC 2", mock_app)

        card_data = {
            "name": "Grizzly Bears",
            "count": 2,
            "mana_cost": "{1}{G}",
            "deck_colors": {"All Decks": {"gihwr": 55.0}},
        }

        # Call the render function
        pile.add_card(card_data)

        # Verify the container was populated with the Tkinter Frame for the card
        children = pile.container.winfo_children()
        assert len(children) == 1

        # Drill into the card frame to verify the text was rendered
        card_frame = children[0]
        labels = [
            w for w in card_frame.winfo_children() if isinstance(w, tkinter.Label)
        ]
        assert len(labels) == 1
        assert "2x Grizzly Bears" in labels[0].cget("text")

    @patch("src.ui.components.CardToolTip._reposition")
    def test_card_tooltip_instantiation(self, mock_repo, root):
        """Verify the complex CardToolTip overlay spawns without throwing layout errors."""
        from src.ui.components import CardToolTip

        # Ensure we don't accidentally block it by passing a Basic Land
        card_data = {
            "name": "Lightning Bolt",
            "rarity": "uncommon",
            "types": ["Instant"],
            "deck_colors": {"All Decks": {"gihwr": 62.0, "iwd": 5.0, "alsa": 2.1}},
        }

        try:
            # We must use scale=1.0 to ensure layout math holds
            CardToolTip.create(root, card_data, images_enabled=False, scale=1.0)

            tooltip = CardToolTip._active_tooltip
            assert tooltip is not None
            assert tooltip.winfo_exists()

            # Verify the data was mapped
            assert "Lightning Bolt" in tooltip.winfo_children()[0].winfo_children()[
                0
            ].cget("text")

            # Cleanup
            tooltip._close()
            assert not tooltip.winfo_exists()
        except Exception as e:
            pytest.fail(f"CardToolTip crashed on initialization: {e}")

    def test_dynamic_treeview_column_drag_and_drop(self, root):
        """Verify columns can be dragged and reordered by users."""

        config = Configuration()
        config.settings.column_configs["test_view"] = ["name", "gihwr", "value"]

        manager = DynamicTreeviewManager(root, "test_view", config, lambda: None)
        tree = manager.tree

        # Headless Tkinter doesn't fully populate internal display properties until drawn,
        # so we mock the display order retrieval function for this isolated test.
        with patch.object(
            tree, "_get_display_order", return_value=["name", "gihwr", "value"]
        ):

            class MockEvent:
                def __init__(self, x):
                    self.x = x
                    self.y = 10

            # Mock identifying columns
            # Column 1 = Name, Column 2 = GIHWR, Column 3 = Value
            tree.identify_region = MagicMock(return_value="heading")
            tree.identify_column = MagicMock(return_value="#2")

            # 1. Start drag on GIHWR
            tree._on_header_press(MockEvent(100))
            assert tree._drag_col == "gihwr"

            # 2. Drag it far enough to register motion
            tree._on_header_motion(MockEvent(150))
            assert tree._dragging is True

            # 3. Release it over Column 3 (Value)
            tree.identify_column = MagicMock(return_value="#3")
            tree._on_header_release(MockEvent(150))

            # The config object should have been updated by the move
            saved_order = config.settings.column_display_orders["test_view"]
            # Expect order to be: name, value, gihwr (because gihwr was dropped over value's index)
            assert saved_order == ["name", "value", "gihwr"]

    def test_scrolled_frame_initialization(self, root):
        """Verify ScrolledFrame layout and coordinate binding."""
        from src.ui.components import ScrolledFrame

        frame = ScrolledFrame(root)

        # Test resize bindings
        class MockEvent:
            height = 500

        frame.canvas.event_generate("<Configure>", height=500)

        assert frame.canvas.winfo_exists()
        assert frame.scrollbar.winfo_exists()
        assert frame.scrollable_frame.winfo_exists()

    def test_dynamic_treeview_context_menu(self, root):
        """Verify right-clicking headers spawns the column configuration menu."""

        config = Configuration()
        config.settings.column_configs["test_view"] = ["name", "gihwr"]

        manager = DynamicTreeviewManager(root, "test_view", config, lambda: None)

        class MockEvent:
            x = 10
            y = 10
            x_root = 100
            y_root = 100

        manager.tree.identify_region = MagicMock(return_value="heading")
        # Click on GIHWR column (#2)
        manager.tree.identify_column = MagicMock(return_value="#2")

        with patch("tkinter.Menu.post") as mock_post:
            manager._show_context_menu(MockEvent())
            mock_post.assert_called_once_with(100, 100)

    def test_signal_meter_and_curve_plot_redraw(self, root):
        """Verify graphical charts update smoothly via data pushes and theme changes."""
        from src.ui.components import SignalMeter, ManaCurvePlot, TypePieChart
        from unittest.mock import MagicMock

        meter = SignalMeter(root)
        # Force a valid width so the draw routine isn't skipped
        meter.canvas.winfo_width = MagicMock(return_value=200)

        meter.update_values({"W": 50.0, "U": 0.0})
        # Verifies the canvas painted something
        assert len(meter.canvas.find_all()) > 0

        curve = ManaCurvePlot(root, ideal_distribution=[0, 0, 4, 3, 2, 1, 0])
        curve.canvas.winfo_width = MagicMock(return_value=200)

        curve.update_curve([1, 1, 1, 1, 1, 1, 1])
        assert len(curve.canvas.find_all()) > 0

        pie = TypePieChart(root)
        pie.canvas.winfo_width = MagicMock(return_value=200)
        pie.update_counts({"Creature": 10, "Instant": 5})
        assert len(pie.canvas.find_all()) > 0

        # A real theme change (Theme.apply) must still restyle the canvases.
        Theme.apply(root, "Dark")
        root.update()

        assert meter.canvas.cget("bg") == Theme.BG_PRIMARY
        assert curve.canvas.cget("bg") == Theme.BG_PRIMARY

        config = Configuration()
        config.settings.column_configs["test_view"] = ["name", "gihwr"]

        manager = DynamicTreeviewManager(root, "test_view", config, lambda: None)

        class MockEvent:
            x = 10
            y = 10
            x_root = 100
            y_root = 100

        manager.tree.identify_region = MagicMock(return_value="heading")
        # Click on GIHWR column (#2)
        manager.tree.identify_column = MagicMock(return_value="#2")

        with patch("tkinter.Menu.post") as mock_post:
            manager._show_context_menu(MockEvent())
            mock_post.assert_called_once_with(100, 100)
        """Verify the complex CardToolTip overlay spawns without throwing layout errors."""
        from src.ui.components import CardToolTip

        # Ensure we don't accidentally block it by passing a Basic Land
        card_data = {
            "name": "Lightning Bolt",
            "rarity": "uncommon",
            "types": ["Instant"],
            "deck_colors": {"All Decks": {"gihwr": 62.0, "iwd": 5.0, "alsa": 2.1}},
        }

        try:
            # We must use scale=1.0 to ensure layout math holds
            CardToolTip.create(root, card_data, images_enabled=False, scale=1.0)

            tooltip = CardToolTip._active_tooltip
            assert tooltip is not None
            assert tooltip.winfo_exists()

            # Verify the data was mapped
            assert "Lightning Bolt" in tooltip.winfo_children()[0].winfo_children()[
                0
            ].cget("text")

            # Cleanup
            tooltip._close()
            assert not tooltip.winfo_exists()
        except Exception as e:
            pytest.fail(f"CardToolTip crashed on initialization: {e}")


class TestColorFilterSelector:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    @pytest.fixture
    def scanner(self):
        scanner = MagicMock()
        scanner.retrieve_color_win_rate.return_value = {
            "Auto": constants.FILTER_OPTION_AUTO,
            "All Decks": constants.FILTER_OPTION_ALL_DECKS,
            "Dimir (55%)": "UB",
        }
        scanner.set_data.get_color_ratings.return_value = {"UB": 55.0}
        return scanner

    @staticmethod
    def _labels(selector):
        menu = selector.option_menu["menu"]
        end = menu.index("end")
        if end is None:
            return []
        return [menu.entrycget(i, "label") for i in range(end + 1)]

    def test_sync_builds_menu_with_leading_options_first(self, root, scanner):
        from src.ui.components import ColorFilterSelector

        sel = ColorFilterSelector(
            root,
            scanner,
            Configuration(),
            leading_options={"Follow": "FOLLOW"},
            default_key="FOLLOW",
        )
        assert sel.sync() is True
        assert self._labels(sel) == ["Follow", "Auto", "All Decks", "Dimir (55%)"]
        assert sel.selected_key == "FOLLOW"
        assert sel.variable.get() == "Follow"

    def test_sync_selects_requested_key_and_falls_back(self, root, scanner):
        from src.ui.components import ColorFilterSelector

        sel = ColorFilterSelector(root, scanner, Configuration())
        sel.sync(selected_key="UB")
        assert sel.variable.get() == "Dimir (55%)"
        assert sel.selected_key == "UB"

        sel.sync(selected_key="WG")  # not in dataset
        assert sel.selected_key == constants.FILTER_OPTION_AUTO
        assert sel.variable.get() == "Auto"

    def test_sync_is_a_noop_when_dataset_unchanged(self, root, scanner):
        from src.ui.components import ColorFilterSelector

        sel = ColorFilterSelector(root, scanner, Configuration())
        sel.sync(selected_key="UB")
        with patch.object(sel.option_menu["menu"], "delete") as rm:
            assert sel.sync() is False
            rm.assert_not_called()
        assert sel.selected_key == "UB"

    def test_empty_dataset_keeps_default_key_as_label(self, root, scanner):
        from src.ui.components import ColorFilterSelector

        scanner.retrieve_color_win_rate.return_value = {}
        sel = ColorFilterSelector(root, scanner, Configuration())
        sel.sync(selected_key="UB")
        assert self._labels(sel) == []
        assert sel.variable.get() == "Auto"
        assert sel.selected_key == "Auto"

    def test_menu_click_sets_variable_and_notifies(self, root, scanner):
        from src.ui.components import ColorFilterSelector

        seen = []
        var = tkinter.StringVar()
        sel = ColorFilterSelector(
            root, scanner, Configuration(), variable=var, on_select=seen.append
        )
        sel.sync()
        sel.option_menu["menu"].invoke(self._labels(sel).index("Dimir (55%)"))
        assert var.get() == "Dimir (55%)"
        assert seen == ["UB"]

    def test_describe_color_respects_filter_format(self, root, scanner):
        from src.ui.components import ColorFilterSelector

        config = Configuration()
        sel = ColorFilterSelector(root, scanner, config)

        config.settings.filter_format = constants.DECK_FILTER_FORMAT_NAMES
        assert sel.describe_color("UB") == "Dimir 55.0%"
        config.settings.filter_format = constants.DECK_FILTER_FORMAT_COLORS
        assert sel.describe_color("UB") == "UB 55.0%"
        assert sel.describe_color("WG") == "WG"  # no rating -> no suffix


class TestSignalMeterScaling:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    def test_small_scores_render_visible_bars(self, root):
        """Sparse-dataset drafts produce whole-draft totals under 10; the top
        color must still fill most of the meter."""
        from src.ui.components import SignalMeter

        meter = SignalMeter(root)
        meter.canvas.winfo_width = MagicMock(return_value=200)
        meter.update_values({"W": 4.0, "U": 1.0, "B": 0.0, "R": 0.0, "G": 0.0})

        rects = [
            meter.canvas.coords(i)
            for i in meter.canvas.find_all()
            if meter.canvas.type(i) == "rectangle"
        ]
        heights = sorted((r[3] - r[1] for r in rects), reverse=True)
        # Bar area: below a small top margin, above the measured color labels.
        usable = meter.canvas_height - meter.label_h - Theme.scaled_val(6)
        assert usable >= Theme.scaled_val(62)
        assert heights[0] >= usable * 0.75
        assert heights[1] == pytest.approx(heights[0] / 4, abs=1.0)


class TestThemeChangeGate:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    def test_callback_runs_once_per_apply_not_per_event(self, root):
        """ttkbootstrap emits <<ThemeChanged>> for every new bootstyle widget;
        only Theme.apply() counts as a theme change."""
        import ttkbootstrap as tb

        calls = []
        Theme.bind_theme_change(root, lambda e: calls.append(e))

        for i in range(5):
            tb.Label(root, text=str(i), bootstyle="info").pack()
        root.event_generate("<<ThemeChanged>>")
        root.update()
        assert calls == []

        Theme.apply(root, "Dark")
        root.update()
        assert len(calls) == 1

        root.event_generate("<<ThemeChanged>>")
        root.update()
        assert len(calls) == 1

    def test_advisor_panel_does_not_rebuild_on_widget_creation(self, root):
        import ttkbootstrap as tb
        from src.ui.advisor_view import AdvisorPanel

        panel = AdvisorPanel(root, Configuration())
        with patch.object(panel, "update_recommendations") as rebuild:
            for i in range(5):
                tb.Button(root, text=str(i), bootstyle="success-outline").pack()
            root.update()
            rebuild.assert_not_called()

            Theme.apply(root, "Dark")
            root.update()
            rebuild.assert_called_once()


class TestAdvisorPanelRows:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    @staticmethod
    def _rec(name, **kw):
        from src.advisor.schema import Recommendation

        fields = dict(contextual_score=50.0, z_score=0.0, wheel_chance=0.0, reasoning=[])
        return Recommendation(card_name=name, **{**fields, **kw})

    @staticmethod
    def _visible_texts(widget):
        """Texts of the packed labels, top to bottom."""
        texts = []
        for child in widget.pack_slaves():
            if child.winfo_class() == "TLabel":
                texts.append(str(child.cget("text")))
            texts.extend(TestAdvisorPanelRows._visible_texts(child))
        return texts

    def _panel(self, root, **kw):
        from src.ui.advisor_view import AdvisorPanel

        panel = AdvisorPanel(root, Configuration(), collapsible=False, **kw)
        panel.pack()
        return panel

    def test_refresh_keeps_the_widgets_and_shows_the_new_cards(self, root):
        panel = self._panel(root)
        panel.update_recommendations([self._rec("Bear"), self._rec("Elf")])
        before = panel.container.winfo_children()

        panel.update_recommendations(
            [self._rec("Wolf", contextual_score=71.0, reasoning=["Fits"]), self._rec("Elf")]
        )

        assert panel.container.winfo_children() == before
        assert self._visible_texts(panel.container) == [
            "71", " | ", "WOLF", "Fits",
            "50", " | ", "ELF", "Tactically superior for your pool",
        ]

    def test_row_count_follows_the_recommendations(self, root):
        panel = self._panel(root)
        cards = [self._rec(n) for n in ("Bear", "Elf", "Wolf", "Ox")]

        def names():
            return self._visible_texts(panel.container)[2::4]

        panel.update_recommendations(cards)
        assert names() == ["BEAR", "ELF", "WOLF"]
        panel.update_recommendations(cards[:1])
        assert names() == ["BEAR"]
        panel.update_recommendations([])
        assert self._visible_texts(panel.container) == ["Calculating tactical scores..."]
        panel.update_recommendations(cards[1:])
        assert names() == ["ELF", "WOLF", "OX"]

    def test_elite_colors_do_not_stay_on_a_reused_row(self, root):
        panel = self._panel(root)
        panel.update_recommendations([self._rec("Bear")])
        name = panel._rows[0]._lbl_name
        normal = (str(name.cget("foreground")), str(name.cget("font")))

        panel.update_recommendations([self._rec("Dragon", is_elite=True)])
        assert (str(name.cget("foreground")), str(name.cget("font"))) != normal
        panel.update_recommendations([self._rec("Bear")])
        assert (str(name.cget("foreground")), str(name.cget("font"))) == normal

    def test_click_reports_the_card_the_row_shows_now(self, root):
        clicked = MagicMock()
        panel = self._panel(root, on_click_callback=clicked)
        panel.update_recommendations([self._rec("Bear")])
        panel.update_recommendations([self._rec("Elf")])
        root.update()

        frame = panel._rows[0].frame
        frame.event_generate("<Button-1>")

        clicked.assert_called_once_with("Elf", frame)

    def test_tooltip_closes_when_its_row_shows_another_card(self, root):
        from src.ui.components import CardToolTip

        panel = self._panel(root)
        panel.update_recommendations([self._rec("Bear")])
        CardToolTip.create(panel._rows[0].frame, {"name": "Bear"}, False, 1.0)
        tooltip = CardToolTip._active_tooltip
        assert tooltip.winfo_exists()

        panel.update_recommendations([self._rec("Elf")])

        assert not tooltip.winfo_exists()
