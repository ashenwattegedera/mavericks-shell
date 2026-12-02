#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SHELL_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
ENV_FILE="/tmp/mavericks-lab.env"
PID_FILE="/tmp/mavericks-lab.pid"
export PATH="$HOME/.cargo/bin:$PATH"

if [[ ! -s "$ENV_FILE" ]]; then
  echo "ERROR: Nested labwc is not running ($ENV_FILE missing). Run start-lab.sh first." >&2
  exit 1
fi

if [[ -f "$PID_FILE" ]] && ! kill -0 "$(cat "$PID_FILE")" 2>/dev/null; then
  echo "ERROR: Nested labwc PID $(cat "$PID_FILE") is no longer running." >&2
  exit 1
fi

HOST_DISPLAY="${WAYLAND_DISPLAY:-}"
# shellcheck disable=SC1090
source "$ENV_FILE"
NESTED_DISPLAY="${WAYLAND_DISPLAY:-}"

if [[ -z "$NESTED_DISPLAY" ]]; then
  echo "ERROR: WAYLAND_DISPLAY missing in $ENV_FILE" >&2
  exit 1
fi

if [[ -n "$HOST_DISPLAY" && "$NESTED_DISPLAY" == "$HOST_DISPLAY" ]]; then
  echo "ERROR: Refusing to launch against host compositor ($HOST_DISPLAY)." >&2
  exit 1
fi

if [[ -f /usr/lib64/libgtk4-layer-shell.so ]]; then
  export LD_PRELOAD="/usr/lib64/libgtk4-layer-shell.so${LD_PRELOAD:+:$LD_PRELOAD}"
fi

export WAYLAND_DISPLAY="$NESTED_DISPLAY"
export GDK_BACKEND=wayland

cd "$SHELL_ROOT"
if [[ "${1:-}" == "--test-app" ]]; then
  echo "==> Launching mavericks-test-app on $WAYLAND_DISPLAY"
  exec cargo run -p test-app
else
  echo "==> Launching mavericks-shell on $WAYLAND_DISPLAY"
  exec cargo run -p shell-runtime
fi
