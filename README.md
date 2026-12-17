# Razer mouse battery in the Windows tray

A tiny Windows app that shows the battery level of your wireless Razer mouse in the taskbar tray.
No Razer Synapse, no installer, no admin rights. One small `.exe`.

Tested with the **Razer DeathAdder V3 Pro**. Other wireless Razer mice that use the same protocol may also work.

## Install

1. Open the [latest release](https://github.com/vlemish/simple-deathadderv3-battery-widget/releases/latest)
   and download `razer-battery-tray.exe`.
2. Move the file to a folder where it can stay, for example `C:\Users\<you>\Apps\`.
   Do this before you turn on "Start with Windows", because Windows starts the app from this location.
3. Double-click the file.

**"Windows protected your PC"?** The app is not code-signed, so Windows SmartScreen may warn you the first time.
Click **More info**, then **Run anyway**.

The app has no window. Look for the mouse icon in the tray, next to the clock.

### Keep the icon visible

Windows 11 hides new tray icons behind the **^** arrow. To show the icon on the taskbar all the time:
**Settings → Personalization → Taskbar → Other system tray icons** → turn on **razer-battery-tray**.

### Start automatically with Windows

Right-click the icon and select **Start with Windows**.

## Use

| What you do | What happens |
|---|---|
| Hover over the icon | Shows the exact battery percentage |
| Left-click | Opens a panel with the mouse name, a battery bar, the percentage, and when the level was last read. Click elsewhere or press Esc to close it. |
| Right-click | Menu: **Refresh now**, **Start with Windows**, **Exit** |

The icon is a mouse outline that fills from the bottom with the battery level:

| Icon | Meaning |
|---|---|
| White fill (black on a light taskbar) | On battery |
| Green fill with a lightning bolt | Charging |
| Red fill | 20% or less |
| Gray | Mouse is asleep or disconnected. Shows the last known level. |

The level updates when you click the icon, every 20 minutes, and when a USB device is connected or disconnected.

## Requirements and dependencies

- **Windows 10 or 11, 64-bit.**
- **Nothing else to install.** No Razer Synapse, no .NET, no Visual C++ Redistributable, no drivers.
  The C runtime is built into the exe, and the app uses only DLLs that ship with Windows
  (`user32`, `gdi32`, `shell32`, `hid`, `cfgmgr32`, `dwmapi`, `advapi32`, and similar).
- **No admin rights.** The app writes only one value under `HKEY_CURRENT_USER`, for "Start with Windows".
- **No network access.** The app talks only to the mouse over USB.

The source code has one library dependency: [`windows`](https://crates.io/crates/windows),
Microsoft's official Rust bindings for the Windows API. It is compiled into the exe.

## Memory and CPU compared with Razer Synapse

| | This app | Razer Synapse |
|---|---|---|
| Download | about 260 KB, one exe | hundreds of MB, installer |
| Background processes | 1 | several services plus the app |
| Memory (private) | about 2–3 MB | typically 150–500 MB combined |
| Memory (working set, Task Manager) | about 15 MB, mostly shared Windows DLLs | not measured |
| CPU | about 0.2 s over 8 hours | varies; services run continuously |

This app's numbers were measured on Windows 11 with a DeathAdder V3 Pro after 8 hours of running.
The Synapse numbers are an estimate. They vary by Synapse version and by the modules you install.
To compare on your own PC, open Task Manager → **Details** and add the **Memory (private working set)** column.

## Troubleshooting

- **Icon is gray:** the mouse is asleep or switched off. Move the mouse, then right-click the icon and select **Refresh now**.
- **No mouse found:** make sure the wireless receiver (dongle) or the cable is connected. Then select **Refresh now**.
- **Wrong or no reading with another Razer mouse:** your model may use a different protocol.
  Open an [issue](https://github.com/vlemish/simple-deathadderv3-battery-widget/issues) and include the model name.

## Uninstall

1. Right-click the icon. If **Start with Windows** is checked, click it to turn it off.
2. Select **Exit**.
3. Delete `razer-battery-tray.exe`.

The app writes nothing else to your PC. The only setting it stores is the "Start with Windows" entry, which step 1 removes.

## Build from source

Requires [Rust](https://rustup.rs/) (stable).

```
cargo build --release
```

Output: `target\release\razer-battery-tray.exe`. `.cargo\config.toml` links the C runtime statically,
so the exe has no runtime dependencies.

## How it works

The app sends Razer's 90-byte HID feature report to the mouse's `MI_00` interface:
command `07 80` reads the battery level, and `07 84` reads the charging state.
It uses the same protocol as [OpenRazer](https://github.com/openrazer/openrazer). See `src/razer.rs`.
