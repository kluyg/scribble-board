#!/bin/sh
# Starts Scribble Board with the Kindle's own interface paused, and always
# brings that interface back afterwards.
#
# KOReader takes touch and the pen for itself, so the app can't run at the same
# time. When started from KOReader, this waits for it to close first.

DIR="$(cd "$(dirname "$0")" && pwd)"
APP="$DIR/bin/scribble-board"
LOG="$DIR/log.txt"
KOREADER_WAIT=300 # Seconds to wait for KOReader to close.
WAIT_PID_FILE=/var/tmp/scribble-board.wait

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

# Runs a command for at most 5 seconds. A Kindle service that hangs must not keep the
# rest from being restored.
briefly() {
    "$@" 2>/dev/null &
    command_pid=$!
    (sleep 5; kill "$command_pid") >/dev/null 2>&1 &
    limit_pid=$!
    wait "$command_pid" 2>/dev/null
    result=$?
    kill "$limit_pid" 2>/dev/null
    return "$result"
}

# Service, property and what it was before the app was started, if known.
wifi_back() {
    [ -n "$3" ] && [ "$(briefly lipc-get-prop "$1" "$2")" != "$3" ] &&
        briefly lipc-set-prop -i "$1" "$2" "$3"
}

restore() {
    trap - EXIT INT TERM HUP
    [ -n "$APP_PID" ] && kill "$APP_PID" 2>/dev/null
    killall -CONT volumd awesome 2>/dev/null
    # The app changes these while it is open. If it crashed, they are still
    # changed.
    briefly lipc-set-prop -i com.lab126.powerd preventScreenSaver 0
    [ -n "$CRASHED" ] && [ -n "$LIGHT" ] &&
        briefly lipc-set-prop -i com.lab126.powerd flIntensity "$LIGHT"
    # Wi-Fi is only on while the app gets the weather. It may have been closed then.
    wifi_back com.lab126.wifid enable "$WIFI"
    wifi_back com.lab126.cmd wirelessEnable "$WIRELESS"
    [ -n "$STATUSBAR" ] && briefly start statusbar >/dev/null
    briefly lipc-set-prop com.lab126.pillow disableEnablePillow enable
    briefly lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home
    say "Kindle interface restored"
}

# Started twice: leave the first one alone.
pidof scribble-board >/dev/null 2>&1 && exit 0

if [ "$1" = "--after-koreader" ]; then
    wait_for_koreader
else
    # What happened last time, such as before the Kindle had to be restarted.
    [ -f "$LOG" ] && mv -f "$LOG" "$DIR/log-previous.txt"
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
if [ -f /var/local/system/userpasswdenabled ]; then
    say "a passcode is set, which may keep the board from noticing that the Kindle woke up"
fi
{
    # Which input devices there are, and what each one can report.
    grep '^[NHB]: \(Name\|Handlers\|ABS\)' /proc/bus/input/devices
    echo "screen turned by the Kindle: $(cat /sys/class/graphics/fb0/rotate)"
} >>"$LOG" 2>/dev/null
# awesome shows the Kindle's sleep screen, so pausing it also leaves the board up
# during sleep. volumd is paused so that plugging in USB only charges, and doesn't
# take the drive with the notes away.
killall -STOP awesome volumd 2>/dev/null

LIGHT=$(lipc-get-prop com.lab126.powerd flIntensity 2>/dev/null)
WIFI=$(lipc-get-prop com.lab126.wifid enable 2>/dev/null)
WIRELESS=$(lipc-get-prop com.lab126.cmd wirelessEnable 2>/dev/null)
say "Wi-Fi: ${WIFI:-no answer}, wireless: ${WIRELESS:-no answer}"
CRASHED=yes
say "starting the app"
# If the app hangs, it asks this script to end it.
SCRIBBLE_BOARD_LAUNCHER=$$ "$APP" >>"$LOG" 2>&1 &
APP_PID=$!

wait "$APP_PID"
CODE=$?
[ "$CODE" -eq 0 ] && CRASHED=
say "exit code: $CODE"
APP_PID=
