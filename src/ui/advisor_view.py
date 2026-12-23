"""
src/ui/advisor_view.py
The Professional Advisor UI Component.
"""

import tkinter
from tkinter import ttk
import ttkbootstrap as tb
from typing import List
from src.advisor.schema import Recommendation
from src.ui.styles import Theme
from src.constants import TAG_VISUALS
from src.ui.components import CardToolTip, CollapsibleFrame


def _set_foreground(label, color, fallback):
    try:
        label.configure(foreground=color)
    except tkinter.TclError:
        label.configure(foreground=fallback)


class _RecommendationRow:
    """The widgets for one recommendation. show() reuses them for another card."""

    def __init__(self, parent, mini_mode, on_click_callback):
        self.card_name = ""
        self._content = None

        # Font Scaling
        self._name_font_size = 14 if mini_mode else 12
        reason_font_size = 11 if mini_mode else 9

        self.frame = tb.Frame(parent)

        # 1. Left Accent Line (Using tk.Frame for a guaranteed solid color block across all OSs)
        self._accent = tkinter.Frame(self.frame, width=Theme.scaled_val(4))
        self._accent.pack(side="left", fill="y", padx=Theme.scaled_val((2, 8)))

        # 2. Content Body
        content_frame = tb.Frame(self.frame)
        content_frame.pack(side="left", fill="both", expand=True)

        header_frame = tb.Frame(content_frame)
        header_frame.pack(fill="x", anchor="w")

        # 3. The Score (Bold, Colored)
        self._lbl_score = tb.Label(
            header_frame, font=Theme.scaled_font(self._name_font_size + 2, "bold")
        )
        self._lbl_score.pack(side="left", anchor="nw")

        # Separator
        lbl_sep = tb.Label(
            header_frame,
            text=" | ",
            font=Theme.scaled_font(self._name_font_size, "bold"),
        )
        _set_foreground(lbl_sep, Theme.TEXT_MUTED, "")
        lbl_sep.pack(
            side="left",
            anchor="nw",
            padx=Theme.scaled_val(4),
            pady=Theme.scaled_val(1),
        )

        # 4. The Card Name
        self._lbl_name = tb.Label(
            header_frame,
            wraplength=Theme.scaled_val(180 if mini_mode else 160),
            justify="left",
        )
        self._lbl_name.pack(side="left", anchor="nw", pady=Theme.scaled_val(2))

        # 5. Reasoning Description & Tags
        self._lbl_reason = tb.Label(
            content_frame,
            font=Theme.scaled_font(reason_font_size),
            wraplength=Theme.scaled_val(250 if mini_mode else 220),
            justify="left",
        )
        self._lbl_reason.pack(anchor="nw", pady=Theme.scaled_val((2, 0)))

        if on_click_callback:
            for w in [
                self.frame,
                content_frame,
                header_frame,
                self._lbl_score,
                lbl_sep,
                self._lbl_name,
                self._lbl_reason,
            ]:
                w.configure(cursor="hand2")
                w.bind(
                    "<Button-1>",
                    lambda e: on_click_callback(self.card_name, self.frame),
                )

    def show(self, rec: Recommendation):
        is_elite = rec.is_elite

        score_text = f"{'★ ' if is_elite else ''}{rec.contextual_score:.0f}"

        reason_text = ""
        if is_elite:
            reason_text += f"ELITE PICK (+{rec.z_score}σ)"
            if rec.reasoning:
                reason_text += f" | {' | '.join(rec.reasoning)}"
        elif rec.reasoning:
            reason_text += " | ".join(rec.reasoning)
        else:
            reason_text += "Tactically superior for your pool"

        if rec.tags:
            tag_strings = [TAG_VISUALS.get(t, t.capitalize()) for t in rec.tags]
            reason_text += f"\n{', '.join(tag_strings)}"

        content = (rec.card_name, is_elite, score_text, reason_text)
        if content != self._content:
            self._close_tooltip()
            self._content = content
            self.card_name = rec.card_name

            color = Theme.SUCCESS if is_elite else Theme.ACCENT
            fallback = "#10b981" if is_elite else "#3b82f6"
            try:
                self._accent.configure(bg=color)
            except tkinter.TclError:
                self._accent.configure(bg=fallback)

            self._lbl_score.configure(text=score_text)
            _set_foreground(self._lbl_score, color, fallback)

            self._lbl_name.configure(
                text=rec.card_name.upper(),
                font=Theme.scaled_font(
                    self._name_font_size, "bold" if is_elite else "normal"
                ),
            )
            # An empty color goes back to the theme's text color
            _set_foreground(self._lbl_name, color if is_elite else "", fallback)

            self._lbl_reason.configure(text=reason_text)

        if not self.frame.winfo_manager():
            self.frame.pack(
                fill="x",
                side="top",
                anchor="nw",
                padx=Theme.scaled_val(20),
                pady=Theme.scaled_val((0, 12)),
            )

    def hide(self):
        if self.frame.winfo_manager():
            self._close_tooltip()
            self.frame.pack_forget()

    def _close_tooltip(self):
        """The tooltip of a clicked row describes the card the row showed then."""
        for child in self.frame.winfo_children():
            if isinstance(child, CardToolTip):
                child._close()


class AdvisorPanel(tb.Frame):
    def __init__(
        self,
        parent,
        configuration,
        collapsible=True,
        mini_mode=False,
        on_click_callback=None,
    ):
        super().__init__(parent)
        self.configuration = configuration
        self.is_collapsible = collapsible
        self.mini_mode = mini_mode
        self.on_click_callback = on_click_callback
        self.last_recs = []
        self._rows: List[_RecommendationRow] = []
        self._lbl_empty = None
        self._build_ui()
        Theme.bind_theme_change(self, self._on_theme_change)

    def _build_ui(self):
        if self.is_collapsible:
            self.collapsible = CollapsibleFrame(
                self,
                title="ADVISOR RECOMMENDATIONS",
                configuration=self.configuration,
                setting_key="advisor_panel",
            )
            self.collapsible.pack(fill="x", side="top", anchor="n")
            self.container = tb.Frame(self.collapsible.content_frame)
        else:
            self.container = tb.Frame(self)

        self.container.pack(fill="both", expand=True, side="top", anchor="n")

    def update_recommendations(self, recs: List[Recommendation]):
        """Renders the top choices with reasoning, score badges, and semantic tags.

        Creating widgets is slow, so rows are kept and only changed content is set."""
        self.last_recs = recs

        # Show top 5 in Mini Mode or Sidebar
        shown = recs[: 5 if self.mini_mode else 3] if recs else []

        if shown:
            if self._lbl_empty is not None:
                self._lbl_empty.pack_forget()
        else:
            if self._lbl_empty is None:
                self._lbl_empty = tb.Label(
                    self.container,
                    text="Calculating tactical scores...",
                    font=Theme.scaled_font(10 if self.mini_mode else 9),
                )
            self._lbl_empty.pack(pady=Theme.scaled_val(10), anchor="center")

        while len(self._rows) < len(shown):
            self._rows.append(
                _RecommendationRow(
                    self.container, self.mini_mode, self.on_click_callback
                )
            )
        for row, rec in zip(self._rows, shown):
            row.show(rec)
        for row in self._rows[len(shown) :]:
            row.hide()

    def _on_theme_change(self, event=None):
        if self.winfo_exists():
            # Colors, fonts and sizes are set when the widgets are created
            for widget in self.container.winfo_children():
                widget.destroy()
            self._rows = []
            self._lbl_empty = None
            self.update_recommendations(self.last_recs)
