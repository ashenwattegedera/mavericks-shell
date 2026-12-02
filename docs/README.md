# mavericks-shell Development Notes

## Nested `labwc` Isolation

Never run `mavericks-shell` against the host GNOME `WAYLAND_DISPLAY`—GNOME Mutter does not implement `zwlr_layer_shell_v1`.
The helper scripts in `lab/scripts/` isolate the nested `labwc` socket in `/tmp/mavericks-lab.env` and verify it differs from the host Wayland socket before running probes or shell binaries.

## Layer Shell & LD_PRELOAD

`gtk4-layer-shell` hooks `libwayland-client` before `libgtk-4`. `lab/scripts/run-shell.sh` automatically prepends `/usr/lib64/libgtk4-layer-shell.so` (if present on Fedora) to `LD_PRELOAD` so `gtk4_layer_shell::is_supported()` works reliably.
