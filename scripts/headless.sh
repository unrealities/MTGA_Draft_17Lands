#!/bin/sh
# Run a command against an invisible X display, e.g.
#   scripts/headless.sh .venv/bin/python -m pytest -q tests --ignore=tests/server
#
# cage provides a headless Wayland output. Inside it, a rootful Xwayland gives
# a plain X server with no window manager, so Tk windows keep the size they
# ask for. (cage's own XWayland maximizes every window to the output.)
if [ -z "$HEADLESS_INNER" ]; then
    export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
    export HEADLESS_INNER=1 HEADLESS_STATUS="$(mktemp)"
    cage -- "$0" "$@" 2>/dev/null
    status=$(cat "$HEADLESS_STATUS" 2>/dev/null)
    rm -f "$HEADLESS_STATUS"
    exit "${status:-1}"
fi

fifo="$(mktemp -u)"
mkfifo "$fifo"
Xwayland -displayfd 3 -geometry 1920x1080 -nolisten tcp 3>"$fifo" >/dev/null 2>&1 &
xpid=$!
read -r display <"$fifo"
rm -f "$fifo"

env WAYLAND_DISPLAY= DISPLAY=":$display" "$@"
echo $? >"$HEADLESS_STATUS"
kill "$xpid" 2>/dev/null
