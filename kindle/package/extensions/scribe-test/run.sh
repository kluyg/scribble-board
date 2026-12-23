#!/bin/sh
# Starts the test app with the Kindle's own interface paused, and always
# brings that interface back afterwards.

DIR="$(cd "$(dirname "$0")" && pwd)"
APP="$DIR/bin/scribe-test"
LOG="$DIR/log.txt"
LIMIT=660 # Seconds. The app quits by itself after 600.

# Started twice: leave the first one alone.
pidof scribe-test >/dev/null 2>&1 && exit 0

if [ ! -f "$APP" ]; then
    echo "missing $APP" >"$LOG"
    exit 1
fi

restore() {
    trap - EXIT INT TERM HUP
    [ -n "$APP_PID" ] && kill "$APP_PID" 2>/dev/null
    [ -n "$WATCH_PID" ] && kill "$WATCH_PID" 2>/dev/null
    killall -CONT KPPMainApp cvm awesome 2>/dev/null
    lipc-set-prop com.lab126.pillow disableEnablePillow enable 2>/dev/null
    lipc-set-prop com.lab126.powerd preventScreenSaver 0 2>/dev/null
}
trap restore EXIT
trap 'exit 1' INT TERM HUP

{
    date
    echo "firmware: $(cat /etc/prettyversion.txt 2>/dev/null)"
    echo "kernel: $(uname -rm)"
} >"$LOG"

lipc-set-prop com.lab126.powerd preventScreenSaver 1 2>/dev/null
lipc-set-prop com.lab126.pillow disableEnablePillow disable 2>/dev/null
# Give the launcher time to finish drawing before it is paused.
sleep 1
killall -STOP awesome cvm KPPMainApp 2>/dev/null

"$APP" >>"$LOG" 2>&1 &
APP_PID=$!
(
    sleep "$LIMIT"
    kill -9 "$APP_PID"
) >/dev/null 2>&1 &
WATCH_PID=$!

wait "$APP_PID"
echo "exit code: $?" >>"$LOG"
APP_PID=
