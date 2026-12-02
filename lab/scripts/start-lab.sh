#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
LAB_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
LABWC_CFG="$LAB_DIR/labwc"
PID_FILE="/tmp/mavericks-lab.pid"
ENV_FILE="/tmp/mavericks-lab.env"
LOG_FILE="/tmp/mavericks-lab.log"

if [[ -z "${WAYLAND_DISPLAY:-}" ]]; then
  echo "ERROR: Host WAYLAND_DISPLAY is not set. Run from an active Wayland desktop session." >&2
  exit 1
fi

HOST_DISPLAY="$WAYLAND_DISPLAY"

if [[ -f "$PID_FILE" ]] && kill -0 "$(cat "$PID_FILE")" 2>/dev/null; then
  echo "Nested labwc is already running (PID $(cat "$PID_FILE"))."
  if [[ -f "$ENV_FILE" ]]; then
    cat "$ENV_FILE"
  fi
  exit 0
fi

rm -f "$ENV_FILE" "$PID_FILE"

STARTUP_CMD="sh -c 'printf \"WAYLAND_DISPLAY=%s\nHOST_WAYLAND_DISPLAY=%s\n\" \"\$WAYLAND_DISPLAY\" \"$HOST_DISPLAY\" > \"$ENV_FILE\"'"

echo "==> Starting nested labwc (host display: $HOST_DISPLAY)"
nohup labwc -C "$LABWC_CFG" -t "Mavericks Shell Lab" -s "$STARTUP_CMD" >"$LOG_FILE" 2>&1 &
LAB_PID=$!
echo "$LAB_PID" > "$PID_FILE"

for _ in $(seq 1 50); do
  if [[ -s "$ENV_FILE" ]]; then
    break
  fi
  if ! kill -0 "$LAB_PID" 2>/dev/null; then
    echo "ERROR: nested labwc exited prematurely. See $LOG_FILE:" >&2
    cat "$LOG_FILE" >&2 || true
    rm -f "$PID_FILE"
    exit 1
  fi
  sleep 0.1
done

if [[ ! -s "$ENV_FILE" ]]; then
  echo "ERROR: timed out waiting for nested labwc socket in $ENV_FILE" >&2
  exit 1
fi

# shellcheck disable=SC1090
source "$ENV_FILE"
if [[ "${WAYLAND_DISPLAY:-}" == "$HOST_DISPLAY" ]]; then
  echo "ERROR: nested WAYLAND_DISPLAY ($WAYLAND_DISPLAY) matches host display!" >&2
  exit 1
fi

echo "==> Nested labwc started (PID $LAB_PID)"
echo "    Nested WAYLAND_DISPLAY=$WAYLAND_DISPLAY"
echo ""
echo "Next steps:"
echo "  1. Probe protocols: $SCRIPT_DIR/probe-protocols.sh"
echo "  2. Launch shell:    $SCRIPT_DIR/run-shell.sh"
echo "  3. Launch test-app: $SCRIPT_DIR/run-shell.sh --test-app"
