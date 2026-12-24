#!/bin/sh
# Starts the test app with the Kindle's own interface paused, and always
# brings that interface back afterwards.
#
# KOReader takes touch and the pen for itself, so the app can't run at the same
# time. When started from KOReader, this waits for it to close first.

DIR="$(cd "$(dirname "$0")" && pwd)"
APP="$DIR/bin/scribe-test"
LOG="$DIR/log.txt"
LIMIT=660         # Seconds. The app quits by itself after 600.
KOREADER_WAIT=300 # Seconds to wait for KOReader to close.
WAIT_PID_FILE=/var/tmp/scribe-test.wait

say() {
    echo "$(date '+%H:%M:%S') $*" >>"$LOG"
}

koreader_running() {
    # koreader.sh runs from this copy and deletes it as its very last step.
    pidof reader.lua >/dev/null 2>&1 || [ -e /var/tmp/koreader.sh ]
}

wait_for_koreader() {
    echo $$ >"$WAIT_PID_FILE"
    waited=0
    while koreader_running; do
        if [ "$waited" -ge "$KOREADER_WAIT" ]; then
            say "KOReader is still open after $KOREADER_WAIT seconds, giving up"
            rm -f "$WAIT_PID_FILE"
            exit 1
        fi
        sleep 1
        waited=$((waited + 1))
    done
    rm -f "$WAIT_PID_FILE"
    say "KOReader closed"
    # Let the Kindle's home screen finish drawing.
    sleep 5
}

restore() {
    trap - EXIT INT TERM HUP
    [ -n "$APP_PID" ] && kill "$APP_PID" 2>/dev/null
    [ -n "$WATCH_PID" ] && kill "$WATCH_PID" 2>/dev/null
    killall -CONT volumd awesome 2>/dev/null
    [ -n "$STATUSBAR" ] && start statusbar >/dev/null 2>&1
    lipc-set-prop com.lab126.pillow disableEnablePillow enable 2>/dev/null
    lipc-set-prop com.lab126.powerd preventScreenSaver 0 2>/dev/null
    lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home 2>/dev/null
    say "Kindle interface restored"
}

# Started twice: leave the first one alone.
pidof scribe-test >/dev/null 2>&1 && exit 0

if [ "$1" = "--after-koreader" ]; then
    wait_for_koreader
else
    {
        date
        echo "firmware: $(cat /etc/prettyversion.txt 2>/dev/null)"
        echo "kernel: $(uname -rm)"
    } >"$LOG"
    if koreader_running; then
        if [ -f "$WAIT_PID_FILE" ] && kill -0 "$(cat "$WAIT_PID_FILE")" 2>/dev/null; then
            say "already waiting for KOReader to close"
            exit 0
        fi
        say "waiting for KOReader to close"
        # Detach, so that closing KOReader doesn't close this too.
        if command -v setsid >/dev/null 2>&1; then
            setsid sh "$0" --after-koreader </dev/null >/dev/null 2>&1 &
        else
            (trap '' HUP; exec sh "$0" --after-koreader) </dev/null >/dev/null 2>&1 &
        fi
        exit 0
    fi
fi

if [ ! -f "$APP" ]; then
    say "missing $APP"
    exit 1
fi

trap restore EXIT
trap 'exit 1' INT TERM HUP

lipc-set-prop com.lab126.powerd preventScreenSaver 1 2>/dev/null
lipc-set-prop com.lab126.pillow disableEnablePillow disable 2>/dev/null
# On newer firmware the status bar is a separate job that would draw over us.
STATUSBAR=
if [ -f /etc/upstart/statusbar.conf ]; then
    STATUSBAR=yes
    stop statusbar >/dev/null 2>&1
fi
# Give the launcher time to finish drawing before it is paused.
sleep 1
# Which way up the Kindle is held. This has to be asked before awesome, which
# answers it, is paused.
KINDLE_HELD=$(lipc-get-prop com.lab126.winmgr accelerometer 2>/dev/null)
export KINDLE_HELD
say "held: ${KINDLE_HELD:-no answer}"
{
    # Which input devices there are, and what each one can report.
    grep '^[NHB]: \(Name\|Handlers\|ABS\)' /proc/bus/input/devices
    echo "screen turned by the Kindle: $(cat /sys/class/graphics/fb0/rotate)"
} >>"$LOG" 2>/dev/null
# volumd is paused so that plugging in USB can't remove the drive mid-test.
killall -STOP awesome volumd 2>/dev/null

say "starting the app"
"$APP" >>"$LOG" 2>&1 &
APP_PID=$!
(
    sleep "$LIMIT"
    kill -9 "$APP_PID"
) >/dev/null 2>&1 &
WATCH_PID=$!

wait "$APP_PID"
say "exit code: $?"
APP_PID=
