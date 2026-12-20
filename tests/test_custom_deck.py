import pytest
import tkinter
from tkinter import ttk
from unittest.mock import MagicMock, patch
from src.ui.windows.custom_deck import CustomDeckPanel
from src.configuration import Configuration
from src.ui.styles import Theme


@pytest.mark.parametrize("nonbasic_count, expected_basics", [(0, 17), (3, 14), (20, 0)])
def test_auto_lands_counts_stacked_copies(nonbasic_count, expected_basics):
    from types import SimpleNamespace

    spells = [
        {"name": f"Spell {i}", "count": 2 if i < 3 else 1,
         "types": ["Creature"], "colors": ["G"], "mana_cost": "{1}{G}", "cmc": 2}
        for i in range(20)
    ]
    lands = ([{"name": "Nonbasic", "types": ["Land"], "count": nonbasic_count}]
             if nonbasic_count else [])
    panel = SimpleNamespace(
        deck_list=spells + lands,
        sb_list=[],
        after=lambda delay, callback: callback(),
        _show_sim_loading=MagicMock(), _show_sim_error=MagicMock(),
        _update_tables=MagicMock(), _render_deck_stats=MagicMock(),
        _update_basics_toolbar=MagicMock(), _run_monte_carlo_task=MagicMock(),
    )

    def make_basics(*args, forced_count):
        return [{"name": "Forest", "types": ["Land", "Basic"], "count": 1}
                for _ in range(forced_count)]

    with patch("src.ui.windows.custom_deck.calculate_dynamic_mana_base", side_effect=make_basics) as optimize:
        CustomDeckPanel._run_auto_lands_task(panel)

    panel._show_sim_error.assert_not_called()
    assert optimize.call_args.kwargs["forced_count"] == expected_basics
    assert sum(c.get("count", 1) for c in panel.deck_list) == 40
    assert sum(c["count"] for c in panel.sb_list) == max(0, nonbasic_count - 17)


def test_auto_lands_moves_trimmed_nonbasics_to_sideboard():
    from types import SimpleNamespace

    spells = [{"name": f"Spell {i}", "count": 1, "types": ["Creature"],
               "colors": ["G"], "mana_cost": "{1}{G}", "cmc": 2} for i in range(38)]

    def land(name, wr, count):
        return {"name": name, "types": ["Land"], "count": count,
                "deck_colors": {"All Decks": {"gihwr": wr}}}

    panel = SimpleNamespace(
        deck_list=spells + [land("Dual A", 58.0, 2), land("Dual B", 50.0, 2)],
        sb_list=[land("Dual B", 50.0, 1)],
        after=lambda delay, callback: callback(),
        _show_sim_loading=MagicMock(), _show_sim_error=MagicMock(),
        _update_tables=MagicMock(), _render_deck_stats=MagicMock(),
        _update_basics_toolbar=MagicMock(), _run_monte_carlo_task=MagicMock(),
    )

    with patch("src.ui.windows.custom_deck.calculate_dynamic_mana_base", return_value=[]):
        CustomDeckPanel._run_auto_lands_task(panel)

    lands = [(c["name"], c["count"]) for c in panel.deck_list if "Land" in c["types"]]
    assert lands == [("Dual A", 2)]
    assert [(c["name"], c["count"]) for c in panel.sb_list] == [("Dual B", 3)]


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

        panel.deck_list = []
        panel._run_monte_carlo_task(panel.deck_list)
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
        panel.build_context = None
        panel.deck_list = [
            {"name": color, "count": count, "types": ["Creature"], "mana_cost": "{" + color + "}"}
            for color, count in zip(colors, [12, 10, 1])
        ]
        panel.deck_list.append({
            "name": "Land", "types": ["Land"],
            "count": 40 - sum(c["count"] for c in panel.deck_list),
        })
        panel.sb_list = []

        with patch(
            "src.card_logic.optimize_deck", return_value=(panel.deck_list, [], {}, "")
        ) as mock_opt:
            CustomDeckPanel._run_auto_optimize_task(panel)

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
        panel.deck_list = [{"name": "Plains", "types": ["Land", "Basic"]}]

        panel._run_auto_lands_task()
        root.update()

        labels = [
            w.cget("text")
            for w in panel.sim_frame.winfo_children()
            if isinstance(w, ttk.Label)
        ]
        assert any("Add spells to the deck first" in text for text in labels)

    def test_add_and_remove_specific_basic_lands(self, root):
        """Verify the Basic Land toolbar accurately injects and removes lands from the main deck array."""
        app_context = MagicMock()
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), app_context)

        assert len(panel.deck_list) == 0

        # Add 2 Mountains
        panel._add_specific_basic("Mountain")
        panel._add_specific_basic("Mountain")

        # Add 1 Forest
        panel._add_specific_basic("Forest")

        assert len(panel.deck_list) == 2  # Two unique entries

        mountain_entry = next(c for c in panel.deck_list if c["name"] == "Mountain")
        assert mountain_entry["count"] == 2
        assert mountain_entry["colors"] == ["R"]

        # Remove 1 Mountain
        panel._remove_specific_basic("Mountain")
        assert mountain_entry["count"] == 1

        # Remove the Forest
        panel._remove_specific_basic("Forest")
        assert not any(c["name"] == "Forest" for c in panel.deck_list)

    def test_clear_deck_moves_to_sideboard(self, root):
        """Verify clicking 'Clear' moves all spells to the sideboard but completely erases basic lands."""
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())

        panel.deck_list = [
            {"name": "Lightning Bolt", "count": 2, "types": ["Instant"]},
            {"name": "Mountain", "count": 10, "types": ["Basic", "Land"]},
        ]
        panel.sb_list = [{"name": "Shock", "count": 1, "types": ["Instant"]}]

        panel._clear_deck()

        # Deck should be completely empty
        assert len(panel.deck_list) == 0

        # Sideboard should now contain the Bolts, but NOT the Mountains
        assert len(panel.sb_list) == 2
        names = [c["name"] for c in panel.sb_list]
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

        assert len(panel.sb_list) == 1
        assert panel.known_pool_size == 1

        # User moves the card to their main deck manually
        panel.deck_list.append(panel.sb_list.pop())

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
        assert len(panel.deck_list) == 1
        assert panel.deck_list[0]["count"] == 1

        # Sideboard should now contain the NEW copy of Card A, and Card B
        assert len(panel.sb_list) == 2
        sb_counts = {c["name"]: c["count"] for c in panel.sb_list}
        assert sb_counts["Card A"] == 1
        assert sb_counts["Card B"] == 1

    def test_import_deck_from_suggest_tab(self, root):
        """Verify the 'Custom Builder' button from Suggest Deck flawlessly overwrites the current arrays."""
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())

        # Pre-existing state
        panel.deck_list = [{"name": "Old Card"}]

        new_deck = [{"name": "New Main Card", "count": 1}]
        new_sb = [{"name": "New SB Card", "count": 1}]

        panel.import_deck(new_deck, new_sb)

        assert len(panel.deck_list) == 1
        assert panel.deck_list[0]["name"] == "New Main Card"
        assert len(panel.sb_list) == 1

    def test_manual_spell_changes_and_new_drafts_reset_imported_scoring(self, root):
        from src.advisor.deck_builder import BuildContext

        draft = MagicMock()
        panel = CustomDeckPanel(root, draft, Configuration(), MagicMock())
        context = BuildContext(("G", "U", "R"), (), 42)
        deck = [{"name": "Bear", "count": 1, "types": ["Creature"]}]
        panel.import_deck(deck, [], context)
        panel._add_specific_basic("Forest")
        assert panel.build_context == context
        panel._move_card(panel.deck_list, panel.sb_list, "Bear")
        assert panel.build_context is None

        panel.import_deck(deck, [], context)
        draft.retrieve_taken_cards.return_value = []
        panel.refresh()
        assert panel.build_context is None

    def test_render_deck_stats_logic(self, root):
        """Verify the UI analytics function correctly parses Pip requirements and Card Types."""
        panel = CustomDeckPanel(root, MagicMock(), Configuration(), MagicMock())

        panel.deck_list = [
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
        ]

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
