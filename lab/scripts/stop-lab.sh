#!/usr/bin/env bash
set -euo pipefail

PID_FILE="/tmp/mavericks-lab.pid"
ENV_FILE="/tmp/mavericks-lab.env"

if [[ -f "$PID_FILE" ]]; then
  pid="$(cat "$PID_FILE")"
  if kill -0 "$pid" 2>/dev/null; then
    echo "==> Stopping nested labwc (PID $pid)"
    kill "$pid"
  else
    echo "==> Stale PID file found ($pid not running)"
  fi
else
  echo "==> No running nested labwc PID file found"
fi

rm -f "$PID_FILE" "$ENV_FILE"
