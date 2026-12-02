# mavericks-shell

GTK4 + libadwaita Wayland desktop shell and nested `labwc` development laboratory for **Mavericks DE**.

> **Sibling Repository Requirement:** Requires `mavericks-core` checked out alongside this repository (`../mavericks-core`). Run `../bootstrap.sh` from the parent `Mavericks/` directory to verify setup.

## Crates

- `shell-runtime` (`mavericks-shell`) — Shell coordinator that loads `MavericksConfig`, starts `WindowTracker`, registers shell actions (`toggle-launcher`, `toggle-edit-mode`), and launches the shell surfaces.
- `desktop` — Full-output `Layer::Background` wallpaper surface (gradient + optional `wallpaper_path` image), starter widgets (`Clock`, `Calendar`, `SystemMonitor`), and Desktop Edit Mode.
- `panel` — Translucent Top Panel (`zwlr_layer_shell_v1` top-anchored, positive exclusive zone) with System menu, live focused app title, launcher trigger, status icons, and live clock.
- `dock` — Floating bottom Dock (`zwlr_layer_shell_v1` bottom-anchored, zero exclusive zone) with `.desktop`-resolved pinned apps, dynamic running app entries, active indicator dots, click-to-focus/launch, and pointer-distance spring neighbor magnification.
- `launcher` — Keyboard-first Spotlight application launcher (`Layer::Overlay`, `KeyboardMode::Exclusive`) powered by `GAppInfo` discovery (`Alt+Space` in nested `labwc`).
- `window-tracker` — Background `zwlr_foreign_toplevel_manager_v1` Wayland client tracking active/running windows and issuing focus/close commands.
- `test-app` (`mavericks-test-app`) — Floating GTK4/libadwaita test window for verifying stacking, focus, and shell restarts without restarting `labwc`.

## Nested `labwc` Workflow

```bash
./lab/scripts/start-lab.sh        # Launch nested labwc inside host GNOME
./lab/scripts/probe-protocols.sh  # Record live protocol globals to mavericks-docs
./lab/scripts/run-shell.sh        # Launch mavericks-shell against nested labwc
./lab/scripts/run-shell.sh --test-app
./lab/scripts/stop-lab.sh         # Stop nested labwc
```
