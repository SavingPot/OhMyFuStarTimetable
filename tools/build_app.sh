#!/usr/bin/env bash
# Build the OhMyFuStar timetable Android app (debug APK).
# Usage: tools/build_app.sh [--install]
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
SHARED_ROOT="$(cd "$REPO_DIR/.." && pwd)"
TOOLS_ROOT="$SHARED_ROOT/tools"
cd "$REPO_DIR"

if [ -d "$TOOLS_ROOT/jdk" ]; then
  export JAVA_HOME="${JAVA_HOME:-$TOOLS_ROOT/jdk}"
  export PATH="$JAVA_HOME/bin:$PATH"
fi

if [ -z "${ANDROID_HOME:-}" ] && [ -d "$TOOLS_ROOT/android-sdk" ]; then
  export ANDROID_HOME="$TOOLS_ROOT/android-sdk"
  export ANDROID_SDK_ROOT="$ANDROID_HOME"
fi
if [ -z "${ANDROID_HOME:-}" ] && [ -d "$REPO_DIR/tools/android-sdk" ]; then
  export ANDROID_HOME="$REPO_DIR/tools/android-sdk"
  export ANDROID_SDK_ROOT="$ANDROID_HOME"
fi

if [ -n "${ANDROID_HOME:-}" ]; then
  SDKMANAGER="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
  if [ -x "$SDKMANAGER" ] && [ ! -d "$ANDROID_HOME/platforms/android-35" ]; then
    yes | "$SDKMANAGER" --sdk_root="$ANDROID_HOME" --licenses >/dev/null 2>&1 || true
    yes | "$SDKMANAGER" --sdk_root="$ANDROID_HOME" \
      'platform-tools' 'platforms;android-35' 'build-tools;35.0.0'
  fi
  echo "sdk.dir=$ANDROID_HOME" > local.properties
fi

GRADLE="$TOOLS_ROOT/gradle-8.9/bin/gradle"
if [ ! -x "$GRADLE" ]; then
  GRADLE="$(command -v gradle || true)"
fi
if [ -z "$GRADLE" ]; then
  echo "Gradle not found (expected $TOOLS_ROOT/gradle-8.9/bin/gradle or gradle on PATH)" >&2
  exit 1
fi

"$GRADLE" --no-daemon --console=plain :app:assembleDebug

mkdir -p "$SHARED_ROOT/out"
APK_OUT="$SHARED_ROOT/out/ohmyfustar-debug.apk"
cp app/build/outputs/apk/debug/app-debug.apk "$APK_OUT"
echo "APK: $APK_OUT"

if [ "${1:-}" = "--install" ]; then
  "$REPO_DIR/tools/install_apk.sh" "$APK_OUT"
  adb shell am start -n dev.ohmyfustar.app/.MainActivity
fi
