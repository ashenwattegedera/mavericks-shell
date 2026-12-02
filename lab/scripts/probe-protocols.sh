#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SHELL_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
DOCS_PROTOCOLS_DIR="$(cd "$SHELL_ROOT/../mavericks-docs/protocols" && pwd)"
ENV_FILE="/tmp/mavericks-lab.env"
PID_FILE="/tmp/mavericks-lab.pid"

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
  echo "ERROR: WAYLAND_DISPLAY not found in $ENV_FILE" >&2
  exit 1
fi

if [[ -n "$HOST_DISPLAY" && "$NESTED_DISPLAY" == "$HOST_DISPLAY" ]]; then
  echo "ERROR: Refusing to probe host compositor ($HOST_DISPLAY)." >&2
  exit 1
fi

if [[ ! -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$NESTED_DISPLAY" ]]; then
  echo "ERROR: Wayland socket $NESTED_DISPLAY does not exist in XDG_RUNTIME_DIR." >&2
  exit 1
fi

echo "==> Probing Wayland globals on nested labwc ($NESTED_DISPLAY)"
INFO_OUTPUT="$(WAYLAND_DISPLAY="$NESTED_DISPLAY" wayland-info)"
LABWC_VER="$(labwc --version 2>&1 | head -n 1 || echo "labwc")"
FEDORA_VER="$(cat /etc/fedora-release 2>/dev/null || echo "Fedora Linux 45")"

python3 - "$INFO_OUTPUT" "$LABWC_VER" "$FEDORA_VER" "$NESTED_DISPLAY" "$DOCS_PROTOCOLS_DIR" <<'PYEOF'
import json
import re
import sys
from datetime import datetime, timezone
from pathlib import Path

info_text, labwc_ver, fedora_ver, nested_display, out_dir = sys.argv[1:6]
out_path = Path(out_dir)

targets = [
    ("zwlr_layer_shell_v1", "required", "Top panel and floating dock"),
    ("wl_output", "required", "Monitor discovery"),
    ("xdg_wm_base", "required", "Normal application windows"),
    ("ext_session_lock_manager_v1", "optional", "Lock-screen experiments"),
    ("zwlr_foreign_toplevel_manager_v1", "optional", "Window focus and dock tracking"),
]

found = {}
for line in info_text.splitlines():
    m = re.search(r"interface:\s*'([^']+)',\s*version:\s*(\d+)", line)
    if m:
        found[m.group(1)] = int(m.group(2))

results = []
missing_required = []
for name, tier, notes in targets:
    avail = name in found
    ver = found.get(name)
    if tier == "required" and not avail:
        missing_required.append(name)
    results.append({
        "name": name,
        "phase1_importance": tier,
        "available": avail,
        "version": ver,
        "functional_test_passed": None,
        "notes": notes,
    })

report = {
    "status": "probed" if not missing_required else "failed_required_protocols",
    "probed_at_utc": datetime.now(timezone.utc).isoformat(),
    "os": fedora_ver,
    "compositor": labwc_ver,
    "nested_wayland_display": nested_display,
    "protocols": results,
}

json_file = out_path / "labwc-fedora45.json"
json_file.write_text(json.dumps(report, indent=2) + "\n")

md_lines = [
    "# Nested `labwc` Protocol Report — Fedora 45",
    "",
    f"- **Status:** `{report['status']}`",
    f"- **Probed At (UTC):** `{report['probed_at_utc']}`",
    f"- **Target OS:** {fedora_ver}",
    f"- **Installed Compositor:** `{labwc_ver}`",
    f"- **Nested Display:** `{nested_display}`",
    "",
    "## Protocol Capabilities",
    "",
    "| Protocol | Phase 1 Tier | Available | Advertised Version | Functional Test | Notes |",
    "| :--- | :--- | :--- | :--- | :--- | :--- |",
]
for item in results:
    tier_label = "Required" if item["phase1_importance"] == "required" else "Optional"
    avail_label = "yes" if item["available"] else "no"
    ver_label = str(item["version"]) if item["version"] is not None else "-"
    func_label = "pending" if item["functional_test_passed"] is None else ("pass" if item["functional_test_passed"] else "fail")
    md_lines.append(
        f"| `{item['name']}` | {tier_label} | {avail_label} | {ver_label} | {func_label} | {item['notes']} |"
    )

md_file = out_path / "labwc-fedora45.md"
md_file.write_text("\n".join(md_lines) + "\n")

print(f"Wrote {md_file} and {json_file}")
if missing_required:
    print(f"ERROR: Missing required Phase 1 protocols: {', '.join(missing_required)}", file=sys.stderr)
    sys.exit(1)
PYEOF
