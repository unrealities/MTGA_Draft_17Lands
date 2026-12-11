"""
src/ui/components.py
Atomic UI Widgets for the MTGA Draft Tool.
"""

import tkinter
from tkinter import ttk, messagebox
import ttkbootstrap as tb
from ttkbootstrap.constants import *
import requests, io, math, re, threading, hashlib, os
from typing import List, Dict, Any, Tuple, Optional
from PIL import Image, ImageTk
from concurrent.futures import ThreadPoolExecutor
from src import constants
from src.card_logic import field_process_sort
from src.ui.styles import Theme


def identify_safe_coordinates(root, window_width, window_height, offset_x, offset_y):
    try:
        pointer_x, pointer_y = root.winfo_pointerx(), root.winfo_pointery()
        screen_width, screen_height = (
            root.winfo_screenwidth(),
            root.winfo_screenheight(),
        )
        if pointer_x + offset_x + window_width > screen_width:
            location_x = pointer_x - offset_x - window_width - 10
        else:
            location_x = pointer_x + offset_x
        if pointer_y + offset_y + window_height > screen_height:
            location_y = pointer_y - offset_y - window_height - 10
        else:
            location_y = pointer_y + offset_y
        return location_x, location_y
    except:
        return offset_x, offset_y


def measure_text(widget, font, text="0"):
    """Return the (width, line height) in pixels of ``text`` drawn in ``font``.

    Fonts are sized in points, so Windows display scaling enlarges them while
    Theme.scaled_val() pixel sizes stay put. Canvas drawings measure their text
    instead of assuming fixed pixel offsets (issue #238).
    """
    width = int(widget.tk.call("font", "measure", font, text))
    height = int(widget.tk.call("font", "metrics", font, "-linespace"))
    return width, height


class AutoScrollbar(ttk.Scrollbar):
    """A scrollbar that hides itself if it's not needed. Only works within the grid geometry manager."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self._is_mapped = True
        self._job = None
        self._needed = True

    def set(self, lo, hi):
        super().set(lo, hi)
        self._needed = not (float(lo) <= 0.0 and float(hi) >= 1.0)
        if self._needed != self._is_mapped:
            if self._job is None:
                self._job = self.after(50, self._update_mapping)

    def _update_mapping(self):
        self._job = None
        if not self.winfo_exists():
            return
        if self._needed != self._is_mapped:
            if self._needed:
                self.grid()
            else:
                self.grid_remove()
            self._is_mapped = self._needed

    def pack(self, **kw):
        raise tkinter.TclError("AutoScrollbar cannot use pack. Use grid instead.")

    def place(self, **kw):
        raise tkinter.TclError("AutoScrollbar cannot use place. Use grid instead.")


class CollapsibleFrame(ttk.Frame):
    def __init__(
        self,
        parent,
        title="",
        expanded=True,
        configuration=None,
        setting_key=None,
        **kwargs,
    ):
        super().__init__(parent, **kwargs)
        self.configuration, self.setting_key = configuration, setting_key
        if self.configuration and self.setting_key:
            self.expanded = self.configuration.settings.collapsible_states.get(
                self.setting_key, expanded
            )
        else:
            self.expanded = expanded
        self.header_frame = ttk.Frame(self)
        self.header_frame.pack(fill="x", expand=False)
        self.toggle_label = ttk.Label(
            self.header_frame,
            text="▼" if self.expanded else "▶",
            width=2,
            font=Theme.scaled_font(10),
            bootstyle="primary",
            cursor="hand2",
        )
        self.toggle_label.pack(
            side="left", padx=Theme.scaled_val((5, 5)), pady=Theme.scaled_val((5, 5))
        )
        self.title_label = ttk.Label(
            self.header_frame,
            text=title.upper(),
            cursor="hand2",
            font=Theme.scaled_font(10, "bold"),
        )
        self.title_label.pack(side="left", pady=Theme.scaled_val((5, 5)))
        self.content_frame = ttk.Frame(self)
        if self.expanded:
            self.content_frame.pack(
                fill="both", expand=True, pady=Theme.scaled_val((5, 0))
            )
        self._apply_bindings()
        Theme.bind_theme_change(self, self._on_theme_change)

    def _apply_bindings(self):
        try:
            if self.winfo_exists():
                for w in [self.header_frame, self.toggle_label, self.title_label]:
                    w.bind("<Button-1>", self.toggle)
        except:
            pass

    def _on_theme_change(self, event=None):
        try:
            if self.winfo_exists():
                self._apply_bindings()
        except:
            pass

    def toggle(self, event=None):
        if not self.winfo_exists():
            return
        self.expanded = not self.expanded
        if self.expanded:
            self.toggle_label.config(text="▼")
            self.content_frame.pack(
                fill="both", expand=True, pady=Theme.scaled_val((5, 0))
            )
        else:
            self.toggle_label.config(text="▶")
            self.content_frame.pack_forget()
        if self.configuration and self.setting_key:
            self.configuration.settings.collapsible_states[self.setting_key] = (
                self.expanded
            )
            from src.configuration import write_configuration

            write_configuration(self.configuration)


class AutocompleteEntry(tb.Entry):
    def __init__(self, master, completion_list, **kwargs):
        super().__init__(master, **kwargs)
        self.completion_list = sorted(completion_list)
        self.hits, self.hit_index = [], 0
        self.configure(bootstyle="primary")
        self.bind("<KeyRelease>", self._on_key_release)
        self.bind("<FocusOut>", lambda e: self.selection_clear())

    def set_completion_list(self, new_list):
        self.completion_list = sorted(new_list)

    def _on_key_release(self, event):
        if event.keysym in ("BackSpace", "Delete", "Left", "Control_L", "Control_R"):
            return
        if event.keysym in ("Return", "Tab", "Right"):
            self.icursor(tkinter.END)
            self.selection_clear()
            return
        if event.keysym in ("Up", "Down"):
            if not self.hits:
                return
            self.hit_index = (
                self.hit_index + (1 if event.keysym == "Down" else -1)
            ) % len(self.hits)
            self._display_suggestion()
            return "break"
        typed = (
            self.get()[0 : self.index(tkinter.SEL_FIRST)]
            if self.selection_present()
            else self.get()
        )
        if not typed:
            self.hits = []
            return
        self.hits = [
            i for i in self.completion_list if i.lower().startswith(typed.lower())
        ]
        if self.hits:
            self.hit_index = 0
            self._display_suggestion(typed)

    def _display_suggestion(self, typed_prefix=None):
        if not self.hits:
            return
        if typed_prefix is None:
            typed_prefix = (
                self.get()[0 : self.index(tkinter.SEL_FIRST)]
                if self.selection_present()
                else self.get()
            )
        suggestion = self.hits[self.hit_index]
        self.delete(0, tkinter.END)
        self.insert(0, suggestion)
        self.select_range(len(typed_prefix), tkinter.END)
        self.icursor(len(typed_prefix))


class CardToolTip(tkinter.Toplevel):
    IMAGE_CACHE_DIR = os.path.join(constants.TEMP_FOLDER, "Images")
    _active_tooltip = None
    _image_executor = ThreadPoolExecutor(max_workers=4)

    # Added LRU Dictionary to manage in-memory image objects so we don't bleed RAM over long sessions
    _in_memory_images = {}
    _MAX_IN_MEMORY_IMAGES = 60

    @classmethod
    def create(cls, parent, card, images_enabled, scale):
        """Factory method ensures only one tooltip exists globally and avoids flickering loops."""
        if cls._active_tooltip and cls._active_tooltip.winfo_exists():
            cls._active_tooltip._close()
        cls._active_tooltip = cls(parent, card, images_enabled, scale)

    @classmethod
    def close_active(cls):
        """Close the open tooltip, if any (e.g. when a new pack arrives)."""
        tip = cls._active_tooltip
        cls._active_tooltip = None
        if tip is not None:
            try:
                tip._close()
            except tkinter.TclError:
                pass

    def __init__(self, parent, card, images_enabled, scale):
        super().__init__(parent)
        self.parent = parent
        self._watch_id = None
        self._focus_bind = None
        try:
            self._build_ui(parent, card, images_enabled, scale)
        except Exception as e:
            from src.logger import create_logger

            create_logger().error(f"Error building tooltip UI: {e}", exc_info=True)
            self.destroy()

    def _build_ui(self, parent, card, images_enabled, scale):
        # --- 1. Basic Land Filter ---
        # Prevent tooltips from appearing for Basic Lands to reduce clutter
        card_types = card.get("types", [])
        card_name = card.get("name", "")
        if (
            "Land" in card_types and "Basic" in card_types
        ) or card_name in constants.BASIC_LANDS:
            self.withdraw()
            self.destroy()
            return

        self.transient(parent.winfo_toplevel())
        self.wm_overrideredirect(True)
        self.withdraw()  # Hide the window while it builds to prevent +0+0 flashing

        try:
            self.attributes("-topmost", True)
        except Exception:
            pass

        self.configure(
            bg=Theme.BG_PRIMARY, highlightthickness=1, highlightbackground=Theme.ACCENT
        )

        try:
            if not os.path.exists(self.IMAGE_CACHE_DIR):
                os.makedirs(self.IMAGE_CACHE_DIR)
        except Exception:
            pass

        name = card.get("name", "Unknown")
        stats = card.get("deck_colors", {})
        urls = card.get("image", [])
        tags = card.get("tags", [])
        rarity = str(card.get("rarity") or "common").capitalize()

        h = tb.Frame(self, bootstyle="secondary")
        h.pack(fill="x")
        rc = (
            "#f97316"
            if rarity == "Mythic"
            else (
                "#eab308"
                if rarity == "Rare"
                else "#38bdf8"
                if rarity == "Uncommon"
                else None
            )
        )
        tb.Label(
            h,
            text=name,
            bootstyle="inverse-secondary",
            font=(Theme.FONT_FAMILY, int(13 * scale), "bold"),
            padding=(10, 6),
        ).pack(side="left")

        lbl_rarity = tb.Label(
            h,
            text=rarity,
            bootstyle="inverse-secondary",
            font=(Theme.FONT_FAMILY, int(10 * scale), "bold"),
            padding=(10, 0),
        )
        if rc:
            lbl_rarity.configure(foreground=rc)
        lbl_rarity.pack(side="right")

        b = tb.Frame(self, padding=Theme.scaled_val(12))
        b.pack(fill="both", expand=True)

        if images_enabled:
            img_w = int(240 * scale)
            img_h = int(335 * scale)

            self.img_frame = tb.Frame(b, width=img_w, height=img_h)
            self.img_frame.pack_propagate(False)
            self.img_frame.pack(side="left", padx=Theme.scaled_val((0, 15)), anchor="n")

            self.img_label = tb.Label(self.img_frame)
            self.img_label.pack(fill="both", expand=True)

            if urls:
                self._load_image_async(urls[0], scale)
            else:
                self.after(0, self._apply_error)

        sf = tb.Frame(b)
        sf.pack(side="left", fill="both", expand=True, anchor="n")
        gs = stats.get("All Decks", {})
        wr, iwd, smp = gs.get("gihwr", 0.0), gs.get("iwd", 0.0), gs.get("samples", 0)
        tb.Label(
            sf,
            text="GLOBAL PERFORMANCE",
            bootstyle="primary",
            font=(Theme.FONT_FAMILY, int(10 * scale), "bold"),
        ).pack(anchor="w")
        gf = tb.Frame(sf)
        gf.pack(anchor="w", fill="x", pady=Theme.scaled_val((4, 12)))

        def fp(v, i=False):
            return "-" if not v else (f"{v:+.1f}%" if i else f"{v:.1f}%")

        def fn(v):
            return "-" if not v else (f"{v:.2f}" if isinstance(v, float) else f"{v:,}")

        mt = [
            [
                ("GIH WR:", fp(wr), Theme.SUCCESS if wr >= 55.0 else Theme.TEXT_MAIN),
                (
                    "IWD:",
                    fp(iwd, True),
                    Theme.ACCENT if iwd >= 3.0 else Theme.TEXT_MAIN,
                ),
            ],
            [
                ("ALSA:", fn(gs.get("alsa", 0.0)), Theme.TEXT_MAIN),
                ("ATA:", fn(gs.get("ata", 0.0)), Theme.TEXT_MAIN),
            ],
            [("Games:", f"{fn(smp)}", Theme.TEXT_MAIN), ("", "", "")],
        ]
        for ri, row in enumerate(mt):
            for ci, (lbl, val, col) in enumerate(row):
                if not lbl:
                    continue
                tb.Label(
                    gf,
                    text=lbl,
                    font=(Theme.FONT_FAMILY, int(9 * scale)),
                ).grid(row=ri, column=ci * 2, sticky="w", padx=Theme.scaled_val((0, 6)))
                tb.Label(
                    gf,
                    text=val,
                    foreground=col,
                    font=(Theme.FONT_FAMILY, int(9 * scale), "bold"),
                ).grid(
                    row=ri,
                    column=ci * 2 + 1,
                    sticky="w",
                    padx=Theme.scaled_val((0, 20)),
                )
        va = sorted(
            [
                k
                for k in stats.keys()
                if k != "All Decks" and stats[k].get("gihwr", 0) > 0
            ],
            key=lambda k: stats[k].get("samples", 0),
            reverse=True,
        )
        if va:
            tb.Label(
                sf,
                text="ARCHETYPE PLAY SHARE",
                bootstyle="success",
                font=(Theme.FONT_FAMILY, int(10 * scale), "bold"),
            ).pack(anchor="w")
            for k in va[:10]:
                rf = tb.Frame(sf)
                rf.pack(anchor="w", fill="x", pady=Theme.scaled_val((2, 0)))
                tb.Label(
                    rf,
                    text=f"• {constants.COLOR_NAMES_DICT.get(k, k)} ({k}):",
                    font=(Theme.FONT_FAMILY, int(9 * scale)),
                ).pack(side="left")
                tb.Label(
                    rf,
                    text=f" {stats[k].get('gihwr', 0.0):.1f}% WR",
                    foreground=(
                        None if stats[k].get("gihwr", 0.0) < 55.0 else Theme.SUCCESS
                    ),
                    font=(Theme.FONT_FAMILY, int(9 * scale), "bold"),
                ).pack(side="left")
        if tags:
            tb.Label(
                sf,
                text="CARD ROLES",
                bootstyle="warning",
                font=(Theme.FONT_FAMILY, int(10 * scale), "bold"),
            ).pack(anchor="w", pady=Theme.scaled_val((12, 4)))
            tb.Label(
                sf,
                text="   ".join(
                    [constants.TAG_VISUALS.get(t, t.capitalize()) for t in tags]
                ),
                font=(Theme.FONT_FAMILY, int(9 * scale), "bold"),
                wraplength=int(280 * scale),
                justify="left",
            ).pack(anchor="w")

        # Anchor to the mouse position AT THE TIME OF CREATION
        self._mouse_x = parent.winfo_pointerx()
        self._mouse_y = parent.winfo_pointery()
        self._reposition()

        # Closing. The tooltip is an always-on-top override-redirect window,
        # so it must never outlive the pointer. A <Leave> binding on the
        # parent misses a pointer that exits through the tooltip itself (no
        # Leave reaches the parent) and, before Python 3.13, unbinding it
        # removed the parent's other <Leave> handlers. Poll the pointer
        # instead, and also close on click, Escape and loss of app focus.
        self.bind("<Button-1>", self._close)
        try:
            top = self.parent.winfo_toplevel()
            self._focus_bind = (top, top.bind("<FocusOut>", self._on_focus_out, add="+"))
            if not getattr(top, "_tooltip_escape_bound", False):
                top.bind("<Escape>", lambda e: CardToolTip.close_active(), add="+")
                top._tooltip_escape_bound = True
        except tkinter.TclError:
            self._focus_bind = None

        self.deiconify()  # Show the window instantly now that geometry is calculated
        self._outside_polls = 0
        self._watch_id = self.after(self.WATCH_MS, self._watch_pointer)

    def _apply_error(self):
        if hasattr(self, "winfo_exists") and self.winfo_exists():
            if hasattr(self, "img_label"):
                self.img_label.configure(
                    text="Image\nUnavailable", 
                    justify="center", 
                    anchor="center",
                    foreground=Theme.ERROR,
                    font=(Theme.FONT_FAMILY, int(12 * Theme.current_scale), "bold")
                )
            self._reposition()
            self.lift()

    WATCH_MS = 150

    @staticmethod
    def _inside(widget, x, y, margin=0):
        rx, ry = widget.winfo_rootx(), widget.winfo_rooty()
        rw, rh = widget.winfo_width(), widget.winfo_height()
        return (rx - margin <= x <= rx + rw + margin
                and ry - margin <= y <= ry + rh + margin)

    def _watch_pointer(self):
        self._watch_id = None
        try:
            if not self.winfo_exists():
                return
            x, y = self.winfo_pointerxy()
            over = (self._inside(self.parent, x, y)
                    or (self.winfo_ismapped() and self._inside(self, x, y, margin=30)))
            # Two consecutive polls outside (~300 ms) so crossing the gap
            # between the row and the tooltip does not close it.
            self._outside_polls = 0 if over else self._outside_polls + 1
            if self._outside_polls >= 2:
                self._close()
                return
        except tkinter.TclError:
            self._close()
            return
        self._watch_id = self.after(self.WATCH_MS, self._watch_pointer)

    def _on_focus_out(self, event=None):
        # FocusOut also fires when focus moves between widgets of the app;
        # only close once focus has left the application entirely.
        def check():
            try:
                if self.winfo_exists() and self.focus_get() is None:
                    self._close()
            except (tkinter.TclError, KeyError):
                pass
        try:
            self.after(50, check)
        except tkinter.TclError:
            pass

    def _close(self, event=None):
        if self._watch_id:
            try:
                self.after_cancel(self._watch_id)
            except tkinter.TclError:
                pass
            self._watch_id = None
        if self._focus_bind:
            top, funcid = self._focus_bind
            self._focus_bind = None
            try:
                # Remove only our handler; Misc.unbind(seq, funcid) drops all
                # handlers for the sequence before Python 3.13.
                script = top.bind("<FocusOut>")
                keep = "\n".join(l for l in script.split("\n") if funcid not in l)
                top.bind("<FocusOut>", keep)
                top.deletecommand(funcid)
            except tkinter.TclError:
                pass
        if CardToolTip._active_tooltip is self:
            CardToolTip._active_tooltip = None
        try:
            if self.winfo_exists():
                self.destroy()
        except tkinter.TclError:
            pass

    def _reposition(self):
        """Calculates bounds using the static initial mouse position so the tooltip doesn't teleport."""
        if not hasattr(self, "winfo_exists") or not self.winfo_exists():
            return

        try:
            self.update_idletasks()

            if not self.winfo_exists():
                return

            # Use reqwidth/reqheight because winfo_width/height return 1px before the window is actually drawn.
            # Since the image frame has a hardcoded size (pack_propagate(False)), the reqheight is perfectly accurate
            # from the exact moment of creation, avoiding expansion overlaps.
            ww = self.winfo_reqwidth()
            wh = self.winfo_reqheight()

            sw = self.winfo_screenwidth()
            sh = self.winfo_screenheight()

            offset_x, offset_y = 25, 25

            # Calculate X (Flip left if it bleeds off the right edge)
            if self._mouse_x + offset_x + ww > sw:
                tx = self._mouse_x - offset_x - ww - 20
            else:
                tx = self._mouse_x + offset_x

            # Calculate Y (Flip ABOVE the cursor if it bleeds off the bottom edge)
            if self._mouse_y + offset_y + wh > sh:
                ty = self._mouse_y - offset_y - wh - 20
            else:
                ty = self._mouse_y + offset_y

            self.geometry(f"+{int(tx)}+{int(ty)}")
            self.lift()
        except tkinter.TclError:
            pass

    def _load_image_async(self, u, s):
        if "scryfall" in u:
            u = u.replace("/small/", "/large/").replace("/normal/", "/large/")

        cache_key = hashlib.md5(u.encode("utf-8")).hexdigest()

        if cache_key in self._in_memory_images:
            # Memory Hit! Instant render.
            self.after(0, lambda: self._apply_image(self._in_memory_images[cache_key]))
            return

        self._image_executor.submit(self._fetch_and_apply_image, u, s, cache_key)

    def _fetch_and_apply_image(self, u, s, cache_key):
        """Moved the core logic into a clean worker method"""
        try:
            if not u:
                if hasattr(self, "winfo_exists"):
                    try:
                        self.after(0, lambda: self._apply_error() if self.winfo_exists() else None)
                    except RuntimeError:
                        pass
                return
            sn = cache_key + ".jpg"
            cp = os.path.join(self.IMAGE_CACHE_DIR, sn)
            if os.path.exists(cp):
                with open(cp, "rb") as fi:
                    r = fi.read()
            else:
                req = requests.get(u, headers={"User-Agent": "MTGADraftTool"}, timeout=5)
                req.raise_for_status()
                r = req.content
                with open(cp, "wb") as fi:
                    fi.write(r)

            im = Image.open(io.BytesIO(r))
            im.thumbnail((int(240 * s), int(335 * s)), Image.Resampling.LANCZOS)

            # Save to LRU dictionary
            if len(CardToolTip._in_memory_images) > CardToolTip._MAX_IN_MEMORY_IMAGES:
                # Remove oldest entry to prevent RAM bloat
                CardToolTip._in_memory_images.pop(
                    next(iter(CardToolTip._in_memory_images))
                )

            CardToolTip._in_memory_images[cache_key] = im

            # Safely route back to Tkinter Main Thread
            if hasattr(self, "winfo_exists"):
                try:
                    self.after(
                        0,
                        lambda: self._apply_image(im) if self.winfo_exists() else None,
                    )
                except RuntimeError:
                    pass
        except Exception as e:
            if hasattr(self, "winfo_exists"):
                try:
                    self.after(
                        0,
                        lambda: self._apply_error() if self.winfo_exists() else None,
                    )
                except RuntimeError:
                    pass

    def _apply_image(self, im):
        if hasattr(self, "winfo_exists") and self.winfo_exists():
            self.tk_img = ImageTk.PhotoImage(im)
            self.img_label.configure(image=self.tk_img)
            # The window height just expanded; recalculate safe bounds to flip it upward if needed
            self._reposition()
            self.lift()


class ModernTreeview(ttk.Treeview):
    def __init__(self, parent, columns, view_id=None, config=None, **kwargs):
        super().__init__(
            parent, columns=columns, show="headings", style="Treeview", **kwargs
        )
        self.view_id = view_id
        self.config = config
        self.sort_group = self._get_sort_group(view_id)

        self.active_fields = []
        self.base_labels = {}
        self.column_sort_state = {i: False for i in columns}
        self.active_sort_column = None

        # Load saved sort state from the global configuration
        if self.config and self.view_id:
            if not hasattr(self.config.settings, "table_sort_states"):
                setattr(self.config.settings, "table_sort_states", {})

            saved_state = self.config.settings.table_sort_states.get(
                self.sort_group, {}
            )
            if saved_state:
                self.active_sort_column = saved_state.get("column")
                # Dynamic index handling means we just map the name ("gihwr"), regardless of where it is
                if self.active_sort_column in self.column_sort_state:
                    self.column_sort_state[self.active_sort_column] = saved_state.get(
                        "reverse", False
                    )
                else:
                    self.active_sort_column = None

        self._drag_col = None
        self._drag_start_x = 0
        self._dragging = False
        self._setup_headers(columns)
        self._setup_row_colors()
        self._setup_column_drag()

        self._pulse_step = 0
        self._last_picked_items = set()
        self._animate_picked_row()

    def _animate_picked_row(self):
        if not self.winfo_exists():
            return

        current_picked = set(
            item
            for item in self.get_children("")
            if "picked" in self.item(item, "tags")
        )

        # Reset animation if new items are picked (e.g. data refreshed)
        if current_picked != self._last_picked_items:
            self._pulse_step = 0
            self._last_picked_items = current_picked

        if current_picked:
            # Sequence for ~1 second (15 frames @ 65ms)
            bg_colors = [
                "#14532d",
                "#166534",
                "#15803d",
                "#16a34a",
                "#22c55e",
                "#4ade80",
                "#22c55e",
                "#16a34a",
                "#15803d",
                "#166534",
                "#15803d",
                "#15803d",
                "#15803d",
                "#15803d",
                "#15803d",
            ]
            fg_colors = [
                "#f8fafc",
                "#f8fafc",
                "#f8fafc",
                "#f8fafc",
                "#0f172a",
                "#0f172a",
                "#0f172a",
                "#f8fafc",
                "#f8fafc",
                "#f8fafc",
                "#ffffff",
                "#ffffff",
                "#ffffff",
                "#ffffff",
                "#ffffff",
            ]

            if self._pulse_step < len(bg_colors):
                idx = self._pulse_step
                self.tag_configure(
                    "picked", background=bg_colors[idx], foreground=fg_colors[idx]
                )
                self._pulse_step += 1
            else:
                # Settle on final solid color after animation ends
                self.tag_configure("picked", background="#15803d", foreground="#ffffff")
        else:
            self._pulse_step = 0
            self.tag_configure("picked", background="#15803d", foreground="#ffffff")

        # Loop roughly at 15 FPS
        self.after(65, self._animate_picked_row)

    def _get_sort_group(self, view_id):
        """Links shared tables (e.g. Main Pack and Mini Pack) so they inherit sorting from each other."""
        if not view_id:
            return "default"
        if view_id in ["pack_table", "overlay_table"]:
            return "pack"
        if view_id in ["taken_table", "overlay_pool_table"]:
            return "pool"
        return view_id

    def _setup_headers(self, columns):
        from src.constants import COLUMN_FIELD_LABELS

        for i in columns:
            if i == "add_btn":
                self.heading(i, text="+")
                self.column(
                    i,
                    width=Theme.scaled_val(40),
                    minwidth=Theme.scaled_val(40),
                    stretch=False,
                    anchor=tkinter.CENTER,
                )
                continue
            l = (
                i
                if "TIER" in i
                else COLUMN_FIELD_LABELS.get(i, str(i).upper()).split(":")[0]
            )
            self.base_labels[i] = l

            if i == self.active_sort_column:
                rev = self.column_sort_state.get(i, False)
                display_text = f"{l} {'▼' if rev else '▲'}"
            else:
                display_text = l

            self.heading(i, text=display_text)
            self.column(
                i,
                width=Theme.scaled_val(160) if i == "name" else Theme.scaled_val(50),
                minwidth=Theme.scaled_val(120) if i == "name" else Theme.scaled_val(30),
                stretch=True,
                anchor=tkinter.W if i == "name" else tkinter.CENTER,
            )

    def _setup_column_drag(self):
        self.bind("<Button-1>", self._on_header_press, add="+")
        self.bind("<B1-Motion>", self._on_header_motion, add="+")
        self.bind("<ButtonRelease-1>", self._on_header_release, add="+")

    def _get_display_order(self):
        """Returns current column display order (excluding add_btn)."""
        dc = self["displaycolumns"]
        if isinstance(dc, str) or (isinstance(dc, tuple) and dc and dc[0] == "#all"):
            return [c for c in self["columns"] if c != "add_btn"]
        return [c for c in dc if c != "add_btn"]

    def _on_header_press(self, event):
        try:
            if self.identify_region(event.x, event.y) != "heading":
                self._drag_col = None
                return

            col_id = self.identify_column(event.x)
            if not col_id:
                self._drag_col = None
                return

            idx = int(col_id.replace("#", "")) - 1
            display_order = self._get_display_order()

            if idx < 0 or idx >= len(display_order):
                self._drag_col = None
                return

            self._drag_col = display_order[idx]
            self._drag_start_x = event.x
            self._dragging = False
        except Exception:
            self._drag_col = None

    def _on_header_motion(self, event):
        try:
            if self._drag_col and abs(event.x - self._drag_start_x) > 8:
                self._dragging = True
                self.configure(cursor="fleur")
        except Exception:
            pass

    def _on_header_release(self, event):
        try:
            self.configure(cursor="")
            if self._drag_col is None:
                return
            if not self._dragging:
                # It was a click — sort
                col = self._drag_col
                self._drag_col = None
                self._handle_sort(col)
                return

            # Handle Drag
            col_id = self.identify_column(event.x)
            if not col_id:
                self._drag_col = None
                self._dragging = False
                return

            target_idx = int(col_id.replace("#", "")) - 1
            display_order = self._get_display_order()

            src_idx = (
                display_order.index(self._drag_col)
                if self._drag_col in display_order
                else -1
            )

            if (
                src_idx >= 0
                and 0 <= target_idx < len(display_order)
                and src_idx != target_idx
            ):
                display_order.insert(target_idx, display_order.pop(src_idx))
                has_add_btn = "add_btn" in self["columns"]
                self["displaycolumns"] = display_order + (
                    ["add_btn"] if has_add_btn else []
                )

                if self.config and self.view_id:
                    if not hasattr(self.config.settings, "column_display_orders"):
                        self.config.settings.column_display_orders = {}
                    self.config.settings.column_display_orders[self.view_id] = (
                        display_order
                    )
                    from src.configuration import write_configuration

                    write_configuration(self.config)

            self._drag_col = None
            self._dragging = False
        except Exception:
            self._drag_col = None
            self._dragging = False

    def _setup_row_colors(self):
        # Bind theme updates so zebra striping changes seamlessly
        Theme.bind_theme_change(
            self, lambda e: self._apply_dynamic_row_colors(), application_wide=False
        )
        self._apply_dynamic_row_colors()

    def _apply_dynamic_row_colors(self):
        from src.ui.styles import Theme

        # Standard Zebra Striping
        self.tag_configure(
            "bw_even", background=Theme.BG_SECONDARY, foreground=Theme.TEXT_MAIN
        )
        self.tag_configure(
            "bw_odd", background=Theme.BG_PRIMARY, foreground=Theme.TEXT_MAIN
        )

        # Colored Highlights (Preserved for "Highlight Row by Mana Cost" setting)
        for t, b, f in [
            ("white", "#f8fafc", "#0f172a"),
            ("blue", "#e0f2fe", "#0369a1"),
            ("black", "#cbd5e1", "#0f172a"),
            ("red", "#fee2e2", "#991b1b"),
            ("green", "#dcfce7", "#166534"),
            ("gold", "#fef3c7", "#92400e"),
            ("colorless", "#e2e8f0", "#1e293b"),
            ("elite_bomb", "#78350f", "#fde047"),
            ("picked", "#15803d", "#ffffff"),
        ]:
            self.tag_configure(
                (
                    f"{t}_card"
                    if "elite" not in t and "picked" not in t
                    else t
                ),
                background=b,
                foreground=f,
            )

    def _handle_sort(self, column, force_reverse=None):
        from src.card_logic import field_process_sort

        if force_reverse is not None:
            self.column_sort_state[column] = force_reverse
        else:
            self.column_sort_state[column] = not self.column_sort_state.get(
                column, False
            )

        rev = self.column_sort_state[column]
        self.active_sort_column = column

        # Persist the sort state centrally so it survives windows swaps
        if self.config and self.view_id:
            if not hasattr(self.config.settings, "table_sort_states"):
                self.config.settings.table_sort_states = {}

            self.config.settings.table_sort_states[self.sort_group] = {
                "column": column,
                "reverse": rev,
            }
            # Commit to disk (safely handles atomic locking behind the scenes)
            from src.configuration import write_configuration

            write_configuration(self.config)

        for i in self["columns"]:
            if i in self.base_labels:
                self.heading(
                    i,
                    text=(
                        f"{self.base_labels[i]} {'▼' if rev else '▲'}"
                        if i == column
                        else self.base_labels[i]
                    ),
                )

        it = [(self.item(k)["values"], k) for k in self.get_children("")]
        try:
            # Sort relies entirely on the physical index to be agnostic of column order!
            ci = list(self["columns"]).index(column)
        except ValueError:
            return

        def _k(t):
            try:
                vals = t[0]
                if not vals or len(vals) <= ci:
                    p = (0, 0.0)
                else:
                    p = field_process_sort(vals[ci])
            except Exception:
                p = (0, 0.0)

            try:
                vals = t[0]
                name_str = str(vals[0]).lower() if vals else ""
            except Exception:
                name_str = ""

            return (
                (p[0], p[1], name_str) if isinstance(p, tuple) else (0, 0.0, name_str)
            )

        try:
            it.sort(key=_k, reverse=rev)
            for i, (v, k) in enumerate(it):
                self.move(k, "", i)

                # Re-apply zebra striping to maintain alternating colors after sort
                tags = self.item(k, "tags")
                tags_list = (
                    list(tags)
                    if isinstance(tags, (list, tuple))
                    else [tags]
                    if tags
                    else []
                )

                # Check if this row is using standard zebra striping or has no tags (for tests)
                # We don't want to overwrite colored highlights like "red_card" or "picked"
                is_zebra = not tags_list or any(
                    t in ["bw_odd", "bw_even"] for t in tags_list
                )

                if is_zebra:
                    # Remove old zebra tags
                    tags_list = [t for t in tags_list if t not in ["bw_odd", "bw_even"]]
                    # Add new zebra tag based on new index
                    tags_list.append("bw_odd" if i % 2 == 0 else "bw_even")
                    self.item(k, tags=tuple(tags_list))
        except Exception:
            pass

    def reapply_sort(self):
        """Forces the tree to re-apply the user's active sort settings after external data injection."""
        # Always pull the freshest state from config in case another window modified it!
        if self.config and self.view_id:
            saved_state = self.config.settings.table_sort_states.get(
                self.sort_group, {}
            )
            if saved_state:
                saved_col = saved_state.get("column")
                saved_rev = saved_state.get("reverse", False)
                # Ensure the inherited sort actually exists in this specific table's columns
                if saved_col in self["columns"]:
                    self.active_sort_column = saved_col
                    self.column_sort_state[saved_col] = saved_rev

        if self.active_sort_column and self.active_sort_column in self["columns"]:
            self._handle_sort(
                self.active_sort_column,
                force_reverse=self.column_sort_state.get(
                    self.active_sort_column, False
                ),
            )
            return True
        return False


class DynamicTreeviewManager(ttk.Frame):
    def __init__(
        self,
        parent,
        view_id,
        configuration,
        on_update_callback,
        static_columns=None,
        **kwargs,
    ):
        super().__init__(parent)
        self.view_id, self.config, self.on_update, self.static_columns, self.kwargs = (
            view_id,
            configuration,
            on_update_callback,
            static_columns,
            kwargs,
        )
        self.tree = None
        self.rebuild(False)

    def rebuild(self, trigger_callback=True):
        if self.tree:
            self.tree.destroy()
        if hasattr(self, "_scrollbar") and self._scrollbar:
            self._scrollbar.destroy()

        self.active_fields = (
            list(self.static_columns)
            if self.static_columns
            else self.config.settings.column_configs.get(
                self.view_id, ["name", "value", "gihwr"]
            )
        )
        self.tree = ModernTreeview(
            self,
            (
                self.active_fields
                if self.static_columns
                else self.active_fields + ["add_btn"]
            ),
            view_id=self.view_id,
            config=self.config,
            **self.kwargs,
        )
        self.tree.active_fields = self.active_fields

        # Restore saved display order if present, while gracefully appending NEW columns
        saved_display = getattr(self.config.settings, "column_display_orders", {}).get(
            self.view_id
        )
        if saved_display:
            valid = [f for f in saved_display if f in self.tree["columns"]]
            new_fields = [
                f for f in self.tree["columns"] if f not in valid and f != "add_btn"
            ]

            combined_display = valid + new_fields
            if combined_display:
                has_add_btn = "add_btn" in self.tree["columns"]
                self.tree["displaycolumns"] = combined_display + (
                    ["add_btn"] if has_add_btn else []
                )

        self.rowconfigure(0, weight=1)
        self.columnconfigure(0, weight=1)
        self.columnconfigure(1, weight=0)

        self._scrollbar = AutoScrollbar(
            self, orient="vertical", command=self.tree.yview
        )
        self.tree.configure(yscrollcommand=self._scrollbar.set)

        self.tree.grid(row=0, column=0, sticky="nsew")
        self._scrollbar.grid(row=0, column=1, sticky="ns")

        # Dynamically lock the column width to the scrollbar's exact size to prevent resizing loops
        def _sync_column_width(e):
            req = self._scrollbar.winfo_reqwidth()
            if req > 1:
                self.columnconfigure(1, minsize=req)

        self._scrollbar.bind("<Configure>", _sync_column_width, add="+")

        if not self.static_columns:
            self.tree.bind("<Button-3>", self._show_context_menu, add="+")
            self.tree.bind("<Control-Button-1>", self._show_context_menu, add="+")
            self.tree.bind("<Button-1>", self._handle_click, add="+")

        if trigger_callback:
            self.on_update()

    def _show_context_menu(self, event):
        region = self.tree.identify_region(event.x, event.y)
        if region != "heading":
            return
        try:
            i = int(self.tree.identify_column(event.x).replace("#", "")) - 1
        except:
            return
        if i >= len(self.active_fields):
            return

        # We must use display order to figure out which column they actually clicked on
        display_order = self.tree._get_display_order()
        if i >= len(display_order):
            return

        field = display_order[i]
        menu = tkinter.Menu(self, tearoff=0)

        if field != "name":
            menu.add_command(
                label=f"Remove '{field.upper()}'",
                command=lambda f=field: self._remove_column_by_name(f),
            )
            menu.add_separator()

        am = tkinter.Menu(menu, tearoff=0)
        menu.add_cascade(label="Add Column", menu=am)
        from src.constants import COLUMN_FIELD_LABELS

        for fi, lb in COLUMN_FIELD_LABELS.items():
            if fi not in self.active_fields:
                am.add_command(label=lb, command=lambda x=fi: self._add_column(x))
        from src.tier_list import TierList

        latest_dataset = getattr(self.config.card_data, "latest_dataset", "")
        set_code = latest_dataset.split("_")[0] if latest_dataset else ""

        _, tier_options = TierList.retrieve_data(set_code)
        if tier_options:
            am.add_separator()
            for display_name, internal_id in tier_options.items():
                if internal_id not in self.active_fields:
                    am.add_command(
                        label=display_name,
                        command=lambda x=internal_id: self._add_column(x),
                    )
        menu.add_separator()
        menu.add_command(label="Reset to Defaults", command=self._reset_defaults)
        menu.post(event.x_root, event.y_root)

    def _handle_click(self, event):
        try:
            if self.tree.identify_region(event.x, event.y) == "heading":
                col_id = self.tree.identify_column(event.x)
                if col_id:
                    col_idx = int(col_id.replace("#", "")) - 1
                    if col_idx == len(self.active_fields):
                        self._show_add_menu(event)
        except Exception:
            pass

    def _show_add_menu(self, event):
        menu = tkinter.Menu(self, tearoff=0)
        from src.constants import COLUMN_FIELD_LABELS

        for f, lb in COLUMN_FIELD_LABELS.items():
            if f not in self.active_fields:
                menu.add_command(label=lb, command=lambda x=f: self._add_column(x))

        from src.tier_list import TierList

        tf = TierList.retrieve_files()
        if tf:
            menu.add_separator()
            for idx, (sc, lb, _, _) in enumerate(tf):
                tn = f"TIER{idx}"
                if tn not in self.active_fields:
                    menu.add_command(
                        label=f"TIER: {lb} ({sc})",
                        command=lambda x=tn: self._add_column(x),
                    )

        menu.post(event.x_root, event.y_root)

    def _add_column(self, field):
        if len(self.active_fields) >= 15:
            return
        self.active_fields.append(field)
        try:
            t = self.winfo_toplevel()
            cw = t.winfo_width()
            rw = (
                Theme.scaled_val(140)
                + (len(self.active_fields) * Theme.scaled_val(40))
                + Theme.scaled_val(40)
            )
            if cw < rw:
                t.geometry(f"{rw}x{t.winfo_height()}")
        except:
            pass
        self._persist()

    def _remove_column_by_name(self, field):
        if len(self.active_fields) > 1 and field in self.active_fields:
            self.active_fields.remove(field)
            self._persist()

    def _reset_defaults(self):
        self.active_fields = ["name", "value", "gihwr"]

        if hasattr(self.config.settings, "column_display_orders"):
            if self.view_id in self.config.settings.column_display_orders:
                del self.config.settings.column_display_orders[self.view_id]

        self._persist()

    def _persist(self):
        from src.configuration import write_configuration

        self.config.settings.column_configs[self.view_id] = self.active_fields
        write_configuration(self.config)
        self.rebuild(True)


class SignalMeter(tb.Frame):
    # Bars are scaled to the strongest color, never below this score. The old
    # floor of 20 was tuned for full-coverage Premier datasets; with sparse
    # Quick Draft win rates whole-draft totals of 5-10 rendered 1-3 px tall.
    SCALE_FLOOR = 5.0

    def __init__(self, parent, **kwargs):
        super().__init__(parent, **kwargs)
        self.scores = {}
        self.canvas = tb.Canvas(self, bg=Theme.BG_PRIMARY, highlightthickness=0)
        self._measure()
        self.canvas.pack(fill=BOTH, expand=True)
        self.canvas.bind("<Configure>", lambda e: self.redraw())
        Theme.bind_theme_change(self, self._on_theme_change)

    def _measure(self):
        self.label_font = Theme.scaled_font(9, "bold")
        label_w, label_h = measure_text(self, self.label_font, "W")
        self.label_h = label_h + Theme.scaled_val(2)
        self.bar_width = max(Theme.scaled_val(20), label_w + Theme.scaled_val(4))
        self.gap = Theme.scaled_val(4)
        # Bars keep at least the 62px (at 100%) they had before labels were measured.
        self.canvas_height = max(
            Theme.scaled_val(80), self.label_h + max(Theme.scaled_val(68), 3 * label_h)
        )
        self.canvas.configure(height=self.canvas_height)

    def _on_theme_change(self, event=None):
        if self.winfo_exists():
            self.canvas.configure(bg=Theme.BG_PRIMARY)
            self._measure()
            self.redraw()

    def update_values(self, scores):
        self.scores = scores
        self.redraw()

    def redraw(self):
        self.canvas.delete("all")
        w = self.canvas.winfo_width()
        if w < 10:
            return
        h = self.canvas.winfo_height()
        if h < 10:
            h = self.canvas_height
        base = h - self.label_h
        cl, cm = (
            ["W", "U", "B", "R", "G"],
            {
                "W": Theme.WARNING,
                "U": Theme.ACCENT,
                "B": "#555555",
                "R": Theme.ERROR,
                "G": Theme.SUCCESS,
            },
        )
        tw = (len(cl) * self.bar_width) + ((len(cl) - 1) * self.gap)
        sx, sc = (
            max(0, (w - tw) / 2),
            max(0, base - Theme.scaled_val(6))
            / max(max(self.scores.values(), default=1), self.SCALE_FLOOR),
        )
        for i, c in enumerate(cl):
            v = self.scores.get(c, 0.0)
            x, bh = sx + (i * (self.bar_width + self.gap)), v * sc
            self.canvas.create_rectangle(
                x,
                base - bh,
                x + self.bar_width,
                base,
                fill=cm[c],
                outline="",
            )
            self.canvas.create_text(
                x + self.bar_width / 2,
                h - self.label_h / 2,
                text=c,
                fill=Theme.TEXT_MAIN,
                font=self.label_font,
            )


class ManaCurvePlot(tb.Frame):
    def __init__(self, parent, ideal_distribution, **kwargs):
        super().__init__(parent, **kwargs)
        self.ideal, self.current = ideal_distribution, [0] * 7
        self.canvas = tb.Canvas(self, bg=Theme.BG_PRIMARY, highlightthickness=0)
        self._measure()
        self.canvas.pack(fill=BOTH, expand=True)
        self.canvas.bind("<Configure>", lambda e: self.redraw())
        Theme.bind_theme_change(self, self._on_theme_change)

    def _measure(self):
        """Size bars and margins from the label fonts at the current DPI."""
        self.count_font = Theme.scaled_font(9, "bold")
        self.axis_font = Theme.scaled_font(8)
        count_w, self.count_h = measure_text(self, self.count_font, "88")
        axis_w, axis_h = measure_text(self, self.axis_font, "6+")
        self.axis_h = axis_h + Theme.scaled_val(2)
        # Each bar is at least as wide as its widest label so neighbours never collide.
        self.bar_width = max(
            Theme.scaled_val(14),
            count_w + Theme.scaled_val(2),
            axis_w + Theme.scaled_val(2),
        )
        self.gap = Theme.scaled_val(2)
        self.canvas_height = max(
            Theme.scaled_val(80),
            self.axis_h + self.count_h + max(Theme.scaled_val(40), 2 * self.count_h),
        )
        self.canvas.configure(height=self.canvas_height)

    def _on_theme_change(self, event=None):
        if self.winfo_exists():
            self.canvas.configure(bg=Theme.BG_PRIMARY)
            self._measure()
            self.redraw()

    def update_curve(self, counts):
        self.current = counts[:6] + [sum(counts[6:])] if len(counts) > 6 else counts
        self.redraw()

    def redraw(self):
        self.canvas.delete("all")
        w = self.canvas.winfo_width()
        if w < 10:
            return
        # Draw into the height actually granted, which a crowded parent can shrink.
        h = self.canvas.winfo_height()
        if h < 10:
            h = self.canvas_height
        bw, gp = self.bar_width, self.gap
        base = h - self.axis_h
        tw = (len(self.current) * bw) + ((len(self.current) - 1) * gp)
        sx, sc = (
            max(0, (w - tw) / 2),
            max(0, base - self.count_h - Theme.scaled_val(2))
            / max(max(self.current, default=0), max(self.ideal, default=0), 5),
        )
        for i, c in enumerate(self.current):
            x, t = sx + (i * (bw + gp)), self.ideal[i] if i < len(self.ideal) else 0
            if t > 0:
                self.canvas.create_rectangle(
                    x,
                    base - (t * sc),
                    x + bw,
                    base,
                    outline=Theme.TEXT_MAIN,
                    width=1,
                    dash=(2, 2),
                )
            cl = (
                Theme.ERROR
                if c > t + 1
                else (
                    Theme.WARNING
                    if c < t and t > 0
                    else Theme.SUCCESS
                    if c >= t
                    else Theme.ACCENT
                )
            )
            self.canvas.create_rectangle(
                x,
                base - (c * sc),
                x + bw,
                base,
                fill=cl,
                outline="",
            )
            if c > 0:
                self.canvas.create_text(
                    x + bw / 2,
                    base - (c * sc) - self.count_h / 2 - 1,
                    text=str(c),
                    fill=Theme.TEXT_MAIN,
                    font=self.count_font,
                )
            self.canvas.create_text(
                x + bw / 2,
                h - self.axis_h / 2,
                text=str(i) if i < 6 else "6+",
                fill=Theme.TEXT_MAIN,
                font=self.axis_font,
            )


class TypePieChart(tb.Frame):
    def __init__(self, parent, **kwargs):
        super().__init__(parent, **kwargs)
        self.counts = {}
        self.canvas = tb.Canvas(self, bg=Theme.BG_PRIMARY, highlightthickness=0)
        self._measure()
        self.canvas.pack(fill=BOTH, expand=True)
        self.canvas.bind("<Configure>", lambda e: self.redraw())
        Theme.bind_theme_change(self, self._on_theme_change)

    def _measure(self):
        """Size the legend rows and donut from the label font at the current DPI."""
        self.label_font = Theme.scaled_font(9)
        self.dot_font = Theme.scaled_font(10)
        self.total_font = Theme.scaled_font(9, "bold")
        _, line_h = measure_text(self, self.label_font)
        self.dot_w = measure_text(self, self.dot_font, "●")[0]
        self.row_h = max(Theme.scaled_val(16), line_h + 1)
        self.pad = Theme.scaled_val(5)
        self.pie_size = max(Theme.scaled_val(80), 5 * line_h)
        self.min_pie_size = max(Theme.scaled_val(40), 3 * line_h)
        self.ring_w = max(Theme.scaled_val(12), int(line_h * 0.8))
        self._resize_canvas()

    def _resize_canvas(self):
        rows = max(len(self.counts), 1)
        self.canvas_height = max(
            Theme.scaled_val(130),
            self.pie_size + 2 * self.pad,
            rows * self.row_h + 2 * self.pad,
        )
        self.canvas.configure(height=self.canvas_height)

    def _on_theme_change(self, event=None):
        if self.winfo_exists():
            self.canvas.configure(bg=Theme.BG_PRIMARY)
            self._measure()
            self.redraw()

    def update_counts(self, counts_dict):
        self.counts = {k: v for k, v in counts_dict.items() if v > 0}
        self._resize_canvas()
        self.redraw()

    def redraw(self):
        self.canvas.delete("all")
        w = self.canvas.winfo_width()
        if w < 10 or not self.counts:
            return
        h = self.canvas.winfo_height()
        if h < 10:
            h = self.canvas_height

        color_map = {
            "Creature": Theme.SUCCESS,
            "Instant": Theme.ACCENT,
            "Sorcery": Theme.ERROR,
            "Enchantment": "#a855f7",
            "Artifact": Theme.WARNING,
            "Planeswalker": "#14b8a6",
            "Battle": "#ec4899",
            "Land": Theme.BG_TERTIARY,
        }

        labels = {lb: f"{lb}: {count}" for lb, count in self.counts.items()}
        text_x = self.dot_w + Theme.scaled_val(4)
        legend_w = text_x + max(
            measure_text(self, self.label_font, t)[0] for t in labels.values()
        )
        # Shrink the donut, never the legend, when the canvas is narrow or short:
        # tighten the gap first, then the donut, and drop it if it can't fit.
        room = w - legend_w - 2 * self.pad
        gap = Theme.scaled_val(20)
        if room - gap < self.min_pie_size:
            gap = Theme.scaled_val(8)
        pie_size = min(self.pie_size, room - gap, h - 2 * self.pad)
        if pie_size < Theme.scaled_val(16):
            pie_size = gap = 0
        pie_r = pie_size / 2
        total_w = legend_w + gap + pie_size
        sx = max(self.pad, (w - total_w) / 2)

        # 1. Draw Legend on the Left
        ly = max(self.pad, (h - len(labels) * self.row_h) / 2) + self.row_h / 2
        for lb, text in labels.items():
            cl = color_map.get(lb, Theme.TEXT_MUTED)
            self.canvas.create_text(
                sx, ly, text="●", fill=cl, font=self.dot_font, anchor="w"
            )
            self.canvas.create_text(
                sx + text_x,
                ly,
                text=text,
                fill=Theme.TEXT_MAIN,
                font=self.label_font,
                anchor="w",
            )
            ly += self.row_h

        if not pie_size:
            return

        # 2. Draw Pie Chart on the Right
        cx = sx + legend_w + gap + pie_r
        cy = h / 2
        tl = sum(self.counts.values())

        a = 90
        for lb, c in self.counts.items():
            cl = color_map.get(lb, Theme.TEXT_MUTED)
            ex = (c / tl) * 360
            self.canvas.create_arc(
                cx - pie_r,
                cy - pie_r,
                cx + pie_r,
                cy + pie_r,
                start=a,
                extent=-ex,
                fill=cl,
                outline="",
                style="pieslice",
            )
            a -= ex

        # Donut Hole
        inner_r = pie_r - min(self.ring_w, pie_r / 3)
        self.canvas.create_oval(
            cx - inner_r,
            cy - inner_r,
            cx + inner_r,
            cy + inner_r,
            fill=Theme.BG_PRIMARY,
            outline="",
        )

        # Total text in center, when the hole is big enough to hold it
        text_w, text_h = measure_text(self, self.total_font, str(tl))
        if max(text_w, text_h) <= 2 * inner_r:
            self.canvas.create_text(
                cx,
                cy,
                text=str(tl),
                fill=Theme.TEXT_MAIN,
                font=self.total_font,
            )


class ScrolledFrame(tb.Frame):
    def __init__(self, parent, **kwargs):
        super().__init__(parent, **kwargs)
        self.rowconfigure(0, weight=1)
        self.columnconfigure(0, weight=1)

        self.scrollbar = AutoScrollbar(
            self, orient="horizontal", bootstyle="secondary-round"
        )
        self.canvas = tb.Canvas(self, bg=Theme.BG_PRIMARY, highlightthickness=0)
        self.canvas.grid(row=0, column=0, sticky="nsew")
        self.scrollbar.grid(row=1, column=0, sticky="ew")

        self.canvas.configure(xscrollcommand=self.scrollbar.set)
        self.scrollbar.configure(command=self.canvas.xview)

        self.scrollable_frame = tb.Frame(self.canvas)
        self.window_id = self.canvas.create_window(
            (0, 0), window=self.scrollable_frame, anchor="nw"
        )
        self.scrollable_frame.bind(
            "<Configure>",
            lambda e: self.canvas.configure(scrollregion=self.canvas.bbox("all")),
        )
        self.canvas.bind(
            "<Configure>",
            lambda e: self.canvas.itemconfig(self.window_id, height=e.height),
        )


class VerticalScrolledFrame(tb.Frame):
    """Vertically scrolling container for ``content``.

    ``content`` always matches the visible width. It stretches to fill the
    visible height while it fits, and scrolls once its requested height grows
    past it, so nothing inside is ever squeezed out of view.
    """

    def __init__(self, parent, padding=0, **kwargs):
        super().__init__(parent, **kwargs)
        self.rowconfigure(0, weight=1)
        self.columnconfigure(0, weight=1)

        self.canvas = tb.Canvas(
            self,
            bg=Theme.BG_PRIMARY,
            highlightthickness=0,
            width=Theme.scaled_val(300),
            height=Theme.scaled_val(150),
        )
        self.scrollbar = AutoScrollbar(
            self, orient="vertical", command=self.canvas.yview
        )
        self.canvas.grid(row=0, column=0, sticky="nsew")
        self.scrollbar.grid(row=0, column=1, sticky="ns")
        self.canvas.configure(yscrollcommand=self.scrollbar.set)

        # The canvas window tracks _inner's requested height; the row minsize
        # keeps that at least the visible height so content can stretch.
        self._inner = tb.Frame(self.canvas)
        self._inner.columnconfigure(0, weight=1)
        self._inner.rowconfigure(0, weight=1)
        self.content = tb.Frame(self._inner, padding=padding)
        self.content.grid(row=0, column=0, sticky="nsew")
        self._window = self.canvas.create_window(
            (0, 0), window=self._inner, anchor="nw"
        )

        self.canvas.bind("<Configure>", self._on_canvas_configure)
        self._inner.bind(
            "<Configure>",
            lambda e: self.canvas.configure(scrollregion=(0, 0, e.width, e.height)),
        )
        Theme.bind_theme_change(self, self._on_theme_change)

    def _on_canvas_configure(self, event):
        self.canvas.itemconfig(self._window, width=event.width)
        self._inner.rowconfigure(0, minsize=event.height)

    def _on_theme_change(self, event=None):
        if self.winfo_exists():
            self.canvas.configure(bg=Theme.BG_PRIMARY)

    def bind_mousewheel(self, widget=None):
        """Scroll on the wheel anywhere over ``widget`` and its descendants."""
        from src.utils import bind_scroll

        widget = widget or self
        bind_scroll(widget, self.canvas.yview_scroll)
        for child in widget.winfo_children():
            self.bind_mousewheel(child)


class CardPile(tb.Frame):
    def __init__(self, parent, title, app_instance, **kwargs):
        super().__init__(parent, **kwargs)
        self.app = app_instance
        tb.Label(
            self,
            text=title,
            font=Theme.scaled_font(10, "bold"),
            bootstyle="inverse-secondary",
            anchor="center",
            padding=Theme.scaled_val(5),
        ).pack(fill=X, pady=Theme.scaled_val((0, 2)))
        self.container = tb.Frame(self)
        self.container.pack(fill=BOTH, expand=True)

    def add_card(self, card_data):
        nm = card_data.get("name", "Unknown")
        ct = card_data.get("mana_cost", "")
        cn = card_data.get("count", 1)

        cl = sorted(
            list(set(re.findall(r"[WUBRG]", ct or ""))),
            key=lambda x: ["W", "U", "B", "R", "G"].index(x) if x in "WUBRG" else 99,
        )
        if not cl:
            cl = ["NC"]

        # We explicitly use a standard tk.Frame here to completely override bootstyle limitations
        # Use a sleek dark background for all cards in the visual view to guarantee readability
        bg_col = "#1e293b"
        fg_col = "#f8fafc"

        ch = tkinter.Frame(self.container, bg=bg_col, cursor="hand2")
        ch.pack(fill=X, pady=Theme.scaled_val(1), padx=Theme.scaled_val(2))

        tx = f"{cn}x {nm}" if cn > 1 else nm

        # Left color strip accent (width 6 is half the old massive block size)
        cv = tkinter.Canvas(
            ch,
            width=Theme.scaled_val(6),
            height=Theme.scaled_val(24),
            bg=bg_col,
            highlightthickness=0,
            cursor="hand2",
        )
        cv.pack(side=LEFT, fill=Y)

        h = Theme.scaled_val(24) / len(cl)
        color_map = {
            "W": "#f8f6f1",
            "U": "#3498db",
            "B": "#8b8b93",  # Lightened gray so black mana clearly shows up against dark background
            "R": "#e74c3c",
            "G": "#00bc8c",
            "NC": "#8e9eae",
        }

        for i, c in enumerate(cl):
            cv.create_rectangle(
                0,
                i * h,
                6,
                (i + 1) * h,
                fill=color_map.get(c, "#8e9eae"),
                outline="",
            )

        # Card Name Label
        lb = tkinter.Label(
            ch,
            text=tx,
            bg=bg_col,
            fg=fg_col,
            font=Theme.scaled_font(10),
            anchor="w",
            padx=Theme.scaled_val(6),
            pady=Theme.scaled_val(2),
            cursor="hand2",
        )
        lb.pack(side=LEFT, fill=BOTH, expand=True)

        def _trigger_tooltip(e):
            CardToolTip.create(
                ch,  # Anchor safely to the row container
                card_data,
                self.app.configuration.features.images_enabled,
                Theme.current_scale,
            )

        # Require an explicit click to view the tooltip to stop erratic hovering/flashing
        ch.bind("<Button-1>", _trigger_tooltip)
        cv.bind("<Button-1>", _trigger_tooltip)
        lb.bind("<Button-1>", _trigger_tooltip)


class ColorFilterSelector(ttk.Frame):
    """
    Dropdown for choosing a deck-color archetype (Auto / All Decks / UB ...)
    backed by the active dataset's color win rates, plus an italic status
    label naming the archetype currently in effect.

    Shared by the top bar (the app-wide Deck Filter) and by tab-local
    overrides such as the Card Pool tab, so the label<->key map, the
    rebuild-only-when-changed rule and the stale-key fallback live in one
    place instead of drifting across copies.

    ``leading_options`` (label -> key) are listed before the dataset entries;
    the Card Pool uses this for its "Follow Deck Filter" entry.
    """

    def __init__(
        self,
        parent,
        scanner,
        configuration,
        variable=None,
        on_select=None,
        leading_options=None,
        default_key=constants.FILTER_OPTION_AUTO,
        caption=None,
        status_first=False,
        **kwargs,
    ):
        super().__init__(parent, **kwargs)
        self.scanner = scanner
        self.configuration = configuration
        self.on_select = on_select
        self.leading_options = dict(leading_options or {})
        self.default_key = default_key
        self.variable = (
            variable if variable is not None else tkinter.StringVar(value="")
        )
        self.filter_map: Dict[str, str] = {}  # display label -> filter key

        if caption:
            ttk.Label(
                self,
                text=caption,
                font=Theme.scaled_font(8, "bold"),
                bootstyle="primary",
            ).pack(side="left", padx=Theme.scaled_val(5))

        self.option_menu = ttk.OptionMenu(
            self, self.variable, "", style="TMenubutton"
        )
        self.status_label = ttk.Label(
            self, text="", font=Theme.scaled_font(9, "italic"), bootstyle="info"
        )
        if status_first:
            self.status_label.pack(side="left", padx=Theme.scaled_val(8))
            self.option_menu.pack(side="left", padx=Theme.scaled_val(2))
        else:
            self.option_menu.pack(side="left", padx=Theme.scaled_val(2))
            self.status_label.pack(side="left", padx=Theme.scaled_val(8))

    # --- state ---

    @property
    def selected_key(self) -> str:
        """Filter key for the current dropdown label (the label itself when
        the dataset has not been loaded yet, e.g. "Auto")."""
        label = self.variable.get()
        return self.filter_map.get(label, label)

    def label_for(self, key) -> Optional[str]:
        return next((lbl for lbl, k in self.filter_map.items() if k == key), None)

    def sync(self, selected_key=None) -> bool:
        """
        Refresh the menu from the active dataset. Tk entries are rebuilt only
        when the option set actually changed, so this is cheap enough to call
        on every refresh tick. ``selected_key`` picks the entry to show
        (default: keep the current one); a key the dataset lacks falls back to
        ``default_key``. Returns True when the menu was rebuilt.
        """
        rate_map = (
            self.scanner.retrieve_color_win_rate(
                self.configuration.settings.filter_format
            )
            or {}
        )
        new_map = {**self.leading_options, **rate_map}
        if selected_key is None:
            selected_key = self.selected_key

        rebuilt = new_map != self.filter_map
        if rebuilt:
            self.filter_map = new_map
            menu = self.option_menu["menu"]
            menu.delete(0, "end")
            for label in new_map:
                menu.add_command(
                    label=label, command=lambda lbl=label: self._select(lbl)
                )

        self.set_key(selected_key)
        return rebuilt

    def set_key(self, key) -> str:
        """Select ``key`` (falling back to ``default_key`` when the dataset
        lacks it) and return the key actually selected."""
        label = self.label_for(key)
        if label is None:
            key = self.default_key
            label = self.label_for(key) or key
        if self.variable.get() != label:
            self.variable.set(label)
        return key

    def _select(self, label):
        # Always set, even when unchanged, so variable traces fire like a
        # plain OptionMenu click would.
        self.variable.set(label)
        if self.on_select:
            self.on_select(self.filter_map.get(label, label))

    # --- presentation ---

    def describe_color(self, color) -> str:
        """'Dimir 55%' or 'UB 55%' depending on filter_format; the win rate
        is omitted when the dataset has none for that archetype."""
        name = color
        if (
            self.configuration.settings.filter_format
            == constants.DECK_FILTER_FORMAT_NAMES
        ):
            name = constants.COLOR_NAMES_DICT.get(color, color)
        try:
            ratings = self.scanner.set_data.get_color_ratings()
            rate = ratings[color] if ratings and color in ratings else None
        except Exception:
            rate = None
        return f"{name} {rate}%" if rate is not None else name

    def set_status(self, text):
        self.status_label.config(text=text)
