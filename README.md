# razer-battery-tray

Tray icon that shows the battery level of a wireless Razer mouse, without Razer Synapse.
Tested with the DeathAdder V3 Pro (`1532:00C3`).

## Icon

A mouse outline that fills from the bottom with the battery level.

| Look | Meaning |
|---|---|
| White fill (black on a light taskbar) | On battery |
| Green fill and a lightning bolt | Charging |
| Red fill | 20% or less |
| Gray | Mouse asleep or disconnected, showing the last known level |

Hover for the exact percentage. Left-click opens a panel with the mouse name, a battery bar, the percentage,
and when it was last read; it closes when you click elsewhere or press Esc.
Right-click: Refresh now, Start with Windows, Exit.

Windows 11 puts new tray icons in the overflow menu. To keep it visible:
Settings → Personalization → Taskbar → Other system tray icons → turn on `razer-battery-tray`.

## Build

```
rustup run stable cargo build --release
```

Output: `target\release\razer-battery-tray.exe`.

## How it works

When you click the icon, every 20 minutes, and 2 seconds after a USB device change, the app sends the Razer 90-byte HID feature
report to the mouse's `MI_00` interface: command `07 80` (battery level) and `07 84` (charging state).
See `src/razer.rs`.
