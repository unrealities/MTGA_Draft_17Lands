import pytest
import tkinter
from tkinter import ttk
from unittest.mock import MagicMock, patch
from src.ui.windows.custom_deck import CustomDeckPanel
from src.configuration import Configuration
from src.deck import Deck
from src.ui.styles import Theme


def sim_labels(panel):
    return [
        w.cget("text")
        for w in panel.sim_frame.winfo_children()
        if isinstance(w, ttk.Label)
    ]


def bears(count):
    return {"name": "Bear", "count": count, "types": ["Creature"], "colors": ["G"],
            "mana_cost": "{1}{G}", "cmc": 2}


class TestCustomDeckPanel:
    @pytest.fixture
    def root(self):
        root = tkinter.Tk()
        Theme.apply(root, "Dark")
        yield root
        root.destroy()

    def test_run_simulation_empty_deck(self, root):
        """Verify simulation gracefully rejects an empty deck."""
        app_context = MagicMock()
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), app_context)

        # Override executor to run inline
        panel.sim_executor.submit = lambda fn, *args, **kwargs: fn(*args, **kwargs)

        panel._run_monte_carlo_task(panel.deck)
        root.update()

        # Should display warning instead of crashing
        labels = [
            w.cget("text")
            for w in panel.sim_frame.winfo_children()
            if isinstance(w, ttk.Label)
        ]
        assert any("Deck must have 40 cards to analyze" in text for text in labels)

    @pytest.mark.parametrize(
        "colors,expected_key",
        [(["U", "W"], "WU"), (["G", "U"], "UG"), (["R", "G", "W"], "RG")],
    )
    def test_auto_optimize_passes_wubrg_archetype_key(
        self, colors, expected_key
    ):
        """The optimizer looks up deck_colors[archetype_key]; the key must be
        WUBRG-ordered like the dataset, not alphabetical (issue #203)."""
        panel = MagicMock()
        deck = Deck.from_lists(
            [
                {"name": color, "count": count, "types": ["Creature"], "mana_cost": "{" + color + "}"}
                for color, count in zip(colors, [12, 10, 1])
            ]
            + [{"name": "Land", "types": ["Land"], "count": 18 if len(colors) == 2 else 17}]
        )

        with patch(
            "src.card_logic.optimize_deck", return_value=([], [], {}, "")
        ) as mock_opt:
            CustomDeckPanel._run_auto_optimize_task(panel, deck)

        assert mock_opt.call_args[0][2] == expected_key
        assert set(mock_opt.call_args[0][3]) == set(colors)
        assert mock_opt.call_args[0][4] is panel.draft.retrieve_set_metrics()
        assert mock_opt.call_args.kwargs["build_context"] is None

    def test_auto_lands_empty_spells(self, root):
        """Verify Auto-lands does not divide by zero if deck has 0 spells."""
        app_context = MagicMock()
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), app_context)
        panel.sim_executor.submit = lambda fn, *args, **kwargs: fn(*args, **kwargs)

        # Deck with only basic lands
        panel.deck = Deck().move_to_main("Plains")

        panel._apply_auto_lands()
        root.update()

        labels = [
            w.cget("text")
            for w in panel.sim_frame.winfo_children()
            if isinstance(w, ttk.Label)
        ]
        assert any("Add spells to the deck first" in text for text in labels)

    def test_auto_lands_applies_at_once_and_simulates_in_the_background(self, root):
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())
        panel.sim_executor = MagicMock()
        panel.deck = Deck.from_lists([bears(23)])

        panel._apply_auto_lands()

        assert {c["name"]: c["count"] for c in panel.deck.main} == {"Bear": 23, "Forest": 17}
        panel.sim_executor.submit.assert_called_once_with(
            panel._run_monte_carlo_task, panel.deck
        )

    def test_simulation_of_an_edited_deck_is_discarded(self, root):
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())
        simulated = panel.deck = Deck.from_lists([bears(40)])

        def edit_while_running(cards, iterations):
            panel._add_specific_basic("Forest")
            return {}

        with patch("src.card_logic.simulate_deck", side_effect=edit_while_running):
            panel._run_monte_carlo_task(simulated)
            root.update()

        assert sim_labels(panel) == ["The deck changed. Run it again."]

    def test_optimizing_an_edited_deck_keeps_the_edit(self, root):
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())
        base = panel.deck = Deck.from_lists([bears(23)]).auto_lands()

        def edit_while_running(*args, **kwargs):
            panel._add_specific_basic("Forest")
            return list(base.main), [], {}, "Optimized"

        with patch("src.card_logic.optimize_deck", side_effect=edit_while_running):
            panel._run_auto_optimize_task(base)
            root.update()

        assert panel.deck.size == 41
        assert sim_labels(panel) == ["The deck changed. Run it again."]

    @pytest.mark.parametrize("optimize", [False, True])
    @pytest.mark.parametrize("edited", [False, True])
    def test_task_errors_apply_only_to_the_current_deck(self, root, optimize, edited):
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())
        original = panel.deck = Deck.from_lists([bears(40)])
        task = panel._run_auto_optimize_task if optimize else panel._run_monte_carlo_task
        worker = "optimize_deck" if optimize else "simulate_deck"

        with (
            patch(f"src.card_logic.{worker}", side_effect=ValueError("Test failure")),
            patch("tkinter.messagebox.showwarning") as warning,
        ):
            task(original)
            if edited:
                panel._add_specific_basic("Forest")
            root.update()

        if edited:
            assert sim_labels(panel) == ["The deck changed. Run it again."]
        else:
            assert any("Test failure" in text for text in sim_labels(panel))
        assert warning.call_count == int(optimize and not edited)

    def test_optimizing_keeps_the_imported_scoring_inputs(self, root):
        from src.advisor.deck_builder import BuildContext

        context = BuildContext(("G",), (), 42)
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())
        panel.deck = Deck.from_lists([bears(40)], [], context)
        swapped = [bears(39), {"name": "Elf", "count": 1, "types": ["Creature"]}]

        with patch("src.card_logic.optimize_deck", return_value=(swapped, [bears(1)], {}, "ok")):
            panel._run_auto_optimize_task(panel.deck)
            root.update()

        assert {c["name"]: c["count"] for c in panel.deck.main} == {"Bear": 39, "Elf": 1}
        assert panel.deck.build_context == context

    def test_add_and_remove_specific_basic_lands(self, root):
        """Verify the Basic Land toolbar accurately injects and removes lands from the main deck array."""
        app_context = MagicMock()
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), app_context)

        def counts():
            return {c["name"]: c["count"] for c in panel.deck.main}

        panel._add_specific_basic("Mountain")
        panel._add_specific_basic("Mountain")
        panel._add_specific_basic("Forest")
        assert counts() == {"Mountain": 2, "Forest": 1}
        assert panel.basic_buttons["Mountain"].cget("text") == "R: 2"

        panel._remove_specific_basic("Mountain")
        panel._remove_specific_basic("Forest")
        assert counts() == {"Mountain": 1}
        assert panel.deck.sideboard == ()

    def test_clear_deck_moves_to_sideboard(self, root):
        """Verify clicking 'Clear' moves all spells to the sideboard but completely erases basic lands."""
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())

        panel.deck = Deck.from_lists(
            [
                {"name": "Lightning Bolt", "count": 2, "types": ["Instant"]},
                {"name": "Mountain", "count": 10, "types": ["Basic", "Land"]},
            ],
            [{"name": "Shock", "count": 1, "types": ["Instant"]}],
        )

        panel._clear_deck()

        # Deck should be completely empty
        assert len(panel.deck.main) == 0

        # Sideboard should now contain the Bolts, but NOT the Mountains
        assert len(panel.deck.sideboard) == 2
        names = [c["name"] for c in panel.deck.sideboard]
        assert "Lightning Bolt" in names
        assert "Shock" in names
        assert "Mountain" not in names

    def test_refresh_appends_new_draft_picks_to_sideboard(self, root):
        """Verify that as the user drafts new cards, they appear in the sideboard without resetting the main deck."""
        mock_draft = MagicMock()

        # Initially, the user has drafted 1 card
        mock_draft.retrieve_taken_cards.return_value = [{"name": "Card A", "count": 1}]

        panel = CustomDeckPanel(root, mock_draft, Configuration(), MagicMock())
        panel.refresh()

        assert len(panel.deck.sideboard) == 1
        assert panel.known_pool_size == 1

        # User moves the card to their main deck manually
        panel._move_to_main("Card A")

        # Draft progresses: User picks a new card (Card B) and another copy of Card A
        mock_draft.retrieve_taken_cards.return_value = [
            {"name": "Card A", "count": 1},
            {"name": "Card A", "count": 1},
            {"name": "Card B", "count": 1},
        ]

        panel.refresh()

        # Known pool size should update to 3
        assert panel.known_pool_size == 3

        # Main deck should still have the 1st copy of Card A untouched
        assert len(panel.deck.main) == 1
        assert panel.deck.main[0]["count"] == 1

        # Sideboard should now contain the NEW copy of Card A, and Card B
        assert len(panel.deck.sideboard) == 2
        sb_counts = {c["name"]: c["count"] for c in panel.deck.sideboard}
        assert sb_counts["Card A"] == 1
        assert sb_counts["Card B"] == 1

    def test_import_deck_from_suggest_tab(self, root):
        """Verify the 'Custom Builder' button from Suggest Deck flawlessly overwrites the current arrays."""
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())

        # Pre-existing state
        panel.deck = Deck.from_lists([{"name": "Old Card"}])

        new_deck = [{"name": "New Main Card", "count": 1}]
        new_sb = [{"name": "New SB Card", "count": 1}]

        panel.import_deck(new_deck, new_sb)

        assert len(panel.deck.main) == 1
        assert panel.deck.main[0]["name"] == "New Main Card"
        assert len(panel.deck.sideboard) == 1

    def test_manual_spell_changes_and_new_drafts_reset_imported_scoring(self, root):
        from src.advisor.deck_builder import BuildContext

        draft = MagicMock()
        panel = CustomDeckPanel(root, draft, Configuration(), MagicMock())
        context = BuildContext(("G", "U", "R"), (), 42)
        deck = [{"name": "Bear", "count": 1, "types": ["Creature"]}]
        panel.import_deck(deck, [], context)
        panel._add_specific_basic("Forest")
        assert panel.deck.build_context == context
        panel._move_to_sideboard("Bear")
        assert panel.deck.build_context is None

        panel.import_deck(deck, [], context)
        draft.retrieve_taken_cards.return_value = []
        panel.refresh()
        assert panel.deck.build_context is None

    def test_render_deck_stats_logic(self, root):
        """Verify the UI analytics function correctly parses Pip requirements and Card Types."""
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())

        panel.deck = Deck.from_lists([
            {
                "name": "Double Red",
                "mana_cost": "{R}{R}",
                "count": 2,
                "types": ["Creature"],
                "cmc": 4,
            },
            {
                "name": "Blue Cantrip",
                "mana_cost": "{U}",
                "count": 1,
                "types": ["Instant"],
                "cmc": 1,
            },
            {
                "name": "Mountain",
                "mana_cost": "",
                "count": 10,
                "types": ["Basic", "Land"],
                "cmc": 0,
            },
        ])

        # Force the UI to build the stats frame
        panel._render_deck_stats()
        root.update_idletasks()

        # Recursively extract text from all labels inside the stats frame and its sub-frames
        def get_all_text(widget):
            texts = []
            for child in widget.winfo_children():
                if isinstance(child, ttk.Label):
                    texts.append(str(child.cget("text")))
                texts.extend(get_all_text(child))
            return texts

        labels = get_all_text(panel.stats_frame)
        combined_text = " ".join(labels)

        assert "Creatures: 2" in combined_text
        assert "Non-Creatures: 1" in combined_text
        assert "Lands: 10" in combined_text

        # Verify Pips: 2 copies of {R}{R} = 4 Red Pips. 1 copy of {U} = 1 Blue Pip.
        assert "Red (R): 4" in combined_text
        assert "Blue (U): 1" in combined_text

        # Verify Curve calculation: ( (4*2) + (1*1) ) / 3 spells = 9 / 3 = 3.0
        assert "Avg CMC: 3.00" in combined_text
