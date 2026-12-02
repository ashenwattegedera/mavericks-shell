# mavericks-shell

GTK4 + libadwaita Wayland desktop shell and nested `labwc` development laboratory for **Mavericks DE**.

> **Sibling Repository Requirement:** Requires `mavericks-core` checked out alongside this repository (`../mavericks-core`). Run `../bootstrap.sh` from the parent `Mavericks/` directory to verify setup.

## Crates

- `shell-runtime` (`mavericks-shell`) — Shell coordinator that initializes design CSS, verifies `gtk4-layer-shell` support, and launches the Desktop Background, Top Panel, and Floating Dock.
- `desktop` — Full-output `Layer::Background` wallpaper surface underneath the panel and dock (`exclusive_zone = -1`, `KeyboardMode::None`).
- `panel` — Translucent Top Panel (`zwlr_layer_shell_v1` top-anchored, positive exclusive zone) with System menu, active app title placeholder, status icons, and live clock.
- `dock` — Floating bottom Dock (`zwlr_layer_shell_v1` bottom-anchored, zero exclusive zone) with starter app icons and pointer-distance spring neighbor magnification.
- `test-app` (`mavericks-test-app`) — Floating GTK4/libadwaita test window for verifying stacking, focus, and shell restarts without restarting `labwc`.

## Nested `labwc` Workflow

```bash
./lab/scripts/start-lab.sh        # Launch nested labwc inside host GNOME
./lab/scripts/probe-protocols.sh  # Record live protocol globals to mavericks-docs
./lab/scripts/run-shell.sh        # Launch mavericks-shell against nested labwc
./lab/scripts/run-shell.sh --test-app
./lab/scripts/stop-lab.sh         # Stop nested labwc
```
