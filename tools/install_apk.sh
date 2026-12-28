#!/usr/bin/env bash
# Install an APK on the connected device.
#
# vivo's package installer shows a "继续安装" confirmation dialog and
# `adb install` blocks until it is tapped. This script runs the install in the
# background, watches the UI and taps the confirmation automatically.
#
# Usage: tools/install_apk.sh <apk> [timeout-seconds]
set -uo pipefail

APK="${1:?usage: install_apk.sh <apk> [timeout-seconds]}"
TIMEOUT="${2:-120}"
LOG="$(mktemp)"
XML_PATH="/sdcard/.ohmyfustar_install_ui.xml"

adb install -r "$APK" >"$LOG" 2>&1 &
PID=$!

deadline=$((SECONDS + TIMEOUT))
confirmed=0

confirm_point() {
    # Echo "x y" of a confirmation button, if the installer dialog is up.
    adb shell uiautomator dump "$XML_PATH" >/dev/null 2>&1 || return 1
    adb shell cat "$XML_PATH" 2>/dev/null | python3 -c '
import re, sys
xml = sys.stdin.read()
for label in ("继续安装", "仍要安装", "立即安装", "安装"):
    for m in re.finditer(r"<node[^>]*text=\"" + label + r"\"[^>]*bounds=\"\[(\d+),(\d+)\]\[(\d+),(\d+)\]\"", xml):
        l, t, r, b = map(int, m.groups())
        print((l + r) // 2, (t + b) // 2)
        sys.exit(0)
sys.exit(1)
'
}

while kill -0 "$PID" 2>/dev/null; do
    if [ "$SECONDS" -ge "$deadline" ]; then
        echo "安装超时（${TIMEOUT}s），可能还需要在手机上手动确认" >&2
        break
    fi
    if point="$(confirm_point)"; then
        # shellcheck disable=SC2086
        adb shell input tap $point >/dev/null 2>&1 && confirmed=1
    fi
    sleep 1
done

wait "$PID"
RC=$?
adb shell rm -f "$XML_PATH" >/dev/null 2>&1 || true
cat "$LOG"

if [ "$RC" -ne 0 ]; then
    exit "$RC"
fi
if [ "$confirmed" = "1" ]; then
    echo "Installed after auto-confirming the vivo dialog."
fi
