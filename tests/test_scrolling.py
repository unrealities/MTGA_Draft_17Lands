"""
tests/test_scrolling.py
Wheel routing and the scrollbar thumb.
"""

import sys
import tkinter
from tkinter import ttk

import pytest

from src.ui import scrolling
from src.ui.scrolling import bind_scroll, install_wheel_handler
from src.ui.styles import Theme


class WheelEvent:
    """A wheel event over ``widget``, measured in notches (positive is down)."""

    def __init__(self, widget, notches, state=0):
        per_notch = (
            1 if sys.platform == "darwin" and tkinter.TkVersion < 8.7 else 120
        )
        self.widget = widget
        self.num = "??"
        self.delta = -notches * per_notch
        self.state = state


def wheel(widget, notches, **kwargs):
    scrolling._on_wheel(WheelEvent(widget, notches, **kwargs))


@pytest.fixture
def root():
    root = tkinter.Tk()
    Theme.apply(root, "Dark")
    # The shared test root is withdrawn; tables only scroll once they are drawn.
    root.deiconify()
    root.update()
    yield root
    root.withdraw()
    root.destroy()


def make_canvas(root, content_height, axis="y"):
    canvas = tkinter.Canvas(root, width=200, height=200, highlightthickness=0)
    canvas.pack()
    content = tkinter.Frame(canvas, width=content_height, height=content_height)
    canvas.create_window((0, 0), window=content, anchor="nw")
    canvas.configure(scrollregion=(0, 0, content_height, content_height))
    bind_scroll(canvas, axis=axis)
    return canvas, content


def make_table(parent, rows):
    table = ttk.Treeview(parent, columns=("a",), show="headings", height=5)
    for i in range(rows):
        table.insert("", "end", values=(i,))
    table.pack()
    install_wheel_handler(table)
    return table


def test_wheel_works_over_widgets_added_later(root):
    canvas, content = make_canvas(root, 1000)
    label = tkinter.Label(content, text="added after bind_scroll")
    label.place(x=0, y=0)
    root.update()

    wheel(label, 1)

    assert canvas.canvasy(0) == pytest.approx(20, abs=1)


def test_binding_twice_does_not_speed_up_scrolling(root):
    canvas, _ = make_canvas(root, 1000)
    bind_scroll(canvas)
    # Tk sends generated wheel events to the focused widget.
    canvas.focus_force()
    root.update()

    canvas.event_generate("<Enter>")
    if root.tk.call("tk", "windowingsystem") == "x11":
        canvas.event_generate("<Button-5>")
    else:
        canvas.event_generate("<MouseWheel>", delta=WheelEvent(canvas, 1).delta)
    root.update()

    assert canvas.canvasy(0) == pytest.approx(20, abs=1)


def test_small_touchpad_steps_add_up_equally_both_ways(root):
    canvas, _ = make_canvas(root, 2000)
    root.update()

    for _ in range(100):
        wheel(canvas, 0.03)
    down = canvas.canvasy(0)
    for _ in range(100):
        wheel(canvas, -0.03)

    assert down == pytest.approx(60, abs=2)
    assert canvas.canvasy(0) == pytest.approx(0, abs=2)


def test_horizontal_area_scrolls_sideways(root):
    canvas, content = make_canvas(root, 1000, axis="x")
    root.update()

    wheel(content, 1)

    assert canvas.canvasx(0) == pytest.approx(20, abs=1)
    assert canvas.canvasy(0) == 0


def test_table_moves_several_rows_and_ignores_shift(root):
    table = make_table(root, 100)
    root.update()

    wheel(table, 1, state=scrolling.SHIFT_MASK)
    assert table.yview()[0] == 0.0
    wheel(table, 1)
    root.update()

    assert table.yview()[0] == pytest.approx(scrolling.TABLE_ROWS_PER_NOTCH / 100)


def test_real_wheel_event_on_table_is_not_handled_twice(root):
    table = make_table(root, 100)
    table.focus_force()
    root.update()

    if root.tk.call("tk", "windowingsystem") == "x11":
        table.event_generate("<Button-5>")
    else:
        table.event_generate("<MouseWheel>", delta=WheelEvent(table, 1).delta)
    root.update()

    assert table.yview()[0] == pytest.approx(scrolling.TABLE_ROWS_PER_NOTCH / 100)


def test_table_that_fits_passes_the_wheel_to_its_panel(root):
    canvas, content = make_canvas(root, 1000)
    table = make_table(content, 2)
    root.update()

    canvas.configure(scrollregion=(0, 0, 1000, 1000))
    wheel(table, 1)

    assert canvas.canvasy(0) > 0


def test_content_that_fits_stays_put(root):
    canvas, content = make_canvas(root, 100)
    root.update()

    wheel(content, 3)

    assert canvas.canvasy(0) == 0


@pytest.mark.parametrize("position", ["start", "middle", "end"])
@pytest.mark.parametrize(
    "style", ["Vertical.TScrollbar", "Horizontal.TScrollbar", "Thin.Vertical.TScrollbar"]
)
def test_scrollbar_thumb_follows_the_mouse(root, style, position):
    """Tk ignores the mouse on ttkbootstrap's own thumb elements."""
    vertical = "Vertical" in style
    canvas, _ = make_canvas(root, 1000, axis="y" if vertical else "x")
    view = canvas.yview if vertical else canvas.xview
    ttk.Combobox(root)  # Builds the thin variant for its popdown.
    bar = ttk.Scrollbar(
        root, orient="vertical" if vertical else "horizontal", command=view
    )
    bar.configure(style=style)
    canvas.configure(**{"yscrollcommand" if vertical else "xscrollcommand": bar.set})
    bar.place(x=0, y=0, **{"height" if vertical else "width": 200})
    view("moveto", 0.4)
    root.update()

    def at(along):
        if vertical:
            return {"x": bar.winfo_width() // 2, "y": along}
        return {"x": along, "y": bar.winfo_height() // 2}

    def thumb_pixels():
        return [i for i in range(200) if bar.identify(**at(i)).endswith("thumb")]

    before = thumb_pixels()
    press = {
        "start": before[0] + 1,
        "middle": before[len(before) // 2],
        "end": before[-1] - 1,
    }[position]
    bar.event_generate("<ButtonPress-1>", **at(press))
    bar.event_generate("<B1-Motion>", **at(press + 40))
    bar.event_generate("<ButtonRelease-1>", **at(press + 40))
    root.update()

    assert thumb_pixels()[0] - before[0] == pytest.approx(40, abs=2)
