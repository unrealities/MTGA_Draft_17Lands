"""
src/ui/scrolling.py
Mouse wheel and touchpad scrolling for the whole app.

Tk delivers wheel events to the widget under the pointer only, so a panel bound
on its canvas stops scrolling as soon as the pointer is over a label inside it.
One application-wide handler looks up the nearest scroll area instead, which
also covers widgets added to a panel later.
"""

import sys
import tkinter

# Rows a table moves per wheel notch, as in other Windows applications.
TABLE_ROWS_PER_NOTCH = 3
# Tk's own canvas scroll unit: a tenth of the visible area.
CANVAS_PAGE_PER_NOTCH = 0.1
SHIFT_MASK = 0x0001

# These handle the wheel themselves through their Tk class bindings.
_NATIVE_WHEEL_CLASSES = {
    "Listbox",
    "Text",
    "TCombobox",
    "TSpinbox",
    "Spinbox",
    "TScrollbar",
    "Scrollbar",
}


def bind_scroll(canvas, axis="y"):
    """Scroll ``canvas`` with the wheel anywhere over it or its descendants."""
    canvas._wheel_axis = axis
    install_wheel_handler(canvas)


def install_wheel_handler(widget):
    """Route wheel events for the application ``widget`` belongs to (once)."""
    root = widget._root()
    if getattr(root, "_wheel_handler_installed", False):
        return
    root._wheel_handler_installed = True

    # Treeview's class bindings move one row per notch and round small touchpad
    # deltas to a full row in one direction and to nothing in the other.
    sequences = ["<MouseWheel>"]
    if root.tk.call("tk", "windowingsystem") == "x11":
        sequences += ["<Button-4>", "<Button-5>"]
    for sequence in sequences:
        root.bind_class("Treeview", sequence, lambda event: None)
        root.bind_all(sequence, _on_wheel, add="+")


def _notches(event):
    """Wheel movement in notches; positive scrolls down or right."""
    if event.num == 4:
        return -1.0
    if event.num == 5:
        return 1.0
    # Aqua reports lines before Tk 8.7 and multiples of 120 from then on.
    if sys.platform == "darwin" and tkinter.TkVersion < 8.7:
        return -float(event.delta)
    return -event.delta / 120


def _on_wheel(event):
    widget = event.widget
    # Tk-internal widgets, such as a combobox popdown, arrive as plain names.
    if isinstance(widget, str) or widget.winfo_class() in _NATIVE_WHEEL_CLASSES:
        return
    notches = _notches(event)
    while widget is not None:
        if widget.winfo_class() == "Treeview":
            if event.state & SHIFT_MASK:
                return  # Tk's own Shift+wheel binding scrolls it sideways.
            axis = "y"
        else:
            axis = getattr(widget, "_wheel_axis", None)
        # An area that shows all its content passes the wheel on to its parent.
        if axis is not None and _overflows(widget, axis):
            _scroll(widget, axis, notches)
            return
        if widget.winfo_toplevel() is widget:
            return
        widget = widget.master


def _overflows(view, axis):
    first, last = view.yview() if axis == "y" else view.xview()
    return first > 0.0 or last < 1.0


def _scroll(view, axis, notches):
    if view.winfo_class() == "Treeview":
        rows = _whole_steps(view, notches * TABLE_ROWS_PER_NOTCH)
        if rows:
            view.yview_scroll(rows, "units")
        return

    first, last = view.yview() if axis == "y" else view.xview()
    visible = view.winfo_height() if axis == "y" else view.winfo_width()
    pixels = _whole_steps(view, notches * CANVAS_PAGE_PER_NOTCH * visible)
    if pixels and visible > 0:
        content = visible / (last - first)
        move = view.yview_moveto if axis == "y" else view.xview_moveto
        move(min(max(first + pixels / content, 0.0), 1.0))


def _whole_steps(view, amount):
    """Whole steps to move now. The fraction carries over to the next event, so
    slow touchpad movement adds up instead of being rounded away."""
    carried = getattr(view, "_wheel_remainder", 0.0)
    if carried * amount < 0:
        carried = 0.0
    total = carried + amount
    steps = int(total)
    view._wheel_remainder = total - steps
    return steps
