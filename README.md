# Razer mouse battery in the tray (Windows and Linux)

A tiny app that shows the battery level of your wireless Razer mouse in the system tray.
No Razer Synapse, no admin rights at runtime, almost no memory or CPU.

Runs on **Windows 10/11** and **Linux** (tested target: Fedora with GNOME or KDE Plasma).
Tested with the **Razer DeathAdder V3 Pro**. Other wireless Razer mice that use the same protocol may also work.

## Install on Windows

1. Open the [latest release](https://github.com/vlemish/simple-deathadderv3-battery-widget/releases/latest)
   and download `razer-battery-tray.exe`.
2. Move the file to a folder where it can stay, for example `C:\Users\<you>\Apps\`.
   Do this before you turn on "Start with Windows", because Windows starts the app from this location.
3. Double-click the file.

**"Windows protected your PC"?** The app is not code-signed, so Windows SmartScreen may warn you the first time.
Click **More info**, then **Run anyway**.

The app has no window. Look for the mouse icon in the tray, next to the clock.

**Keep the icon visible:** Windows 11 hides new tray icons behind the **^** arrow. To show the icon on the taskbar all the time:
**Settings → Personalization → Taskbar → Other system tray icons** → turn on **razer-battery-tray**.

**Start automatically:** right-click the icon and select **Start with Windows**.

## Install on Linux (Fedora)

1. Open the [latest release](https://github.com/vlemish/simple-deathadderv3-battery-widget/releases/latest)
   and download the `.rpm` file.
2. Install it:
   ```
   sudo dnf install ./razer-battery-tray-*.x86_64.rpm
   ```
   The package also installs a udev rule that lets you read the mouse without root.
3. **GNOME only** (Fedora Workstation): GNOME shows tray icons only with the AppIndicator extension.
   The package installs it; turn it on once, then log out and back in:
   ```
   gnome-extensions enable appindicatorsupport@rgcjonas.gmail.com
   ```
   KDE Plasma needs nothing extra.
4. Unplug the wireless receiver and plug it back in, so the new access rule applies.
5. Start **Razer Battery Tray** from the app menu.

**Start automatically:** open the tray icon's menu and select **Start on login**.

## Use

| What you do | Windows | Linux |
|---|---|---|
| See the level | Hover over the icon | KDE: hover over the icon. GNOME: open the menu; the first two rows show the name and level. |
| Details | Left-click: a panel with the mouse name, a battery bar, the percentage, and when the level was last read | KDE: left-click. GNOME: double-click or middle-click. A notification shows the same details. |
| Menu | Right-click: **Refresh now**, **Start with Windows**, **Exit** | Right-click (GNOME: left-click): **Refresh now**, **Start on login**, **Exit** |

Linux shows a notification instead of the Windows panel, because Wayland does not let apps place a window next to the tray icon.

The icon is a mouse outline that fills from the bottom with the battery level:

| Icon | Meaning |
|---|---|
| White fill (black on a light taskbar) | On battery |
| Green fill with a lightning bolt | Charging |
| Red fill | 20% or less |
| Gray | Mouse is asleep or disconnected. Shows the last known level. |

The level updates when you click the icon, every 20 minutes, and when a USB device is connected or disconnected.

## Requirements and dependencies

**Windows**
- Windows 10 or 11, 64-bit.
- Nothing else to install. No Razer Synapse, no .NET, no Visual C++ Redistributable, no drivers.
  The C runtime is built into the exe, and the app uses only DLLs that ship with Windows
  (`user32`, `gdi32`, `shell32`, `hid`, `cfgmgr32`, `dwmapi`, `advapi32`, and similar).
- No admin rights. The app writes only one value under `HKEY_CURRENT_USER`, for "Start with Windows".

**Linux**
- 64-bit Linux with a desktop that shows tray icons (StatusNotifierItem): KDE Plasma, or GNOME with the AppIndicator extension.
- One static binary with no library dependencies, not even glibc. It talks to the desktop over D-Bus with its own small client.
- `sudo` once, to install the package (the udev rule needs it). The app itself runs as your user.
  "Start on login" writes one file: `~/.config/autostart/razer-battery-tray.desktop`.

**Both:** no network access. The app talks only to the mouse over USB.

The source code has two library dependencies, each for one platform:
[`windows`](https://crates.io/crates/windows) (Microsoft's Rust bindings for the Windows API) and
[`libc`](https://crates.io/crates/libc) (Linux system calls). Both are compiled into the binary.

## Memory and CPU compared with Razer Synapse

| | This app (Windows) | This app (Linux) | Razer Synapse |
|---|---|---|---|
| Download | about 260 KB, one exe | about 220 KB rpm (460 KB binary) | hundreds of MB, installer |
| Background processes | 1 (1 thread) | 1 (1 thread) | several services plus the app |
| Memory (private) | about 2–3 MB | about 0.5 MB | typically 150–500 MB combined |
| Memory (working set / RSS) | about 15 MB, mostly shared Windows DLLs | about 0.5 MB | not measured |
| CPU | about 0.2 s over 8 hours | about 0 when idle | varies; services run continuously |

Windows numbers were measured on Windows 11 with a DeathAdder V3 Pro after 8 hours of running.
Linux numbers were measured in a test session without a mouse; expect them to be similar with one.
The Synapse numbers are an estimate. They vary by Synapse version and by the modules you install.

To compare on your own PC:
- Windows: Task Manager → **Details**, add the **Memory (private working set)** column.
- Linux: `grep -E 'Rss|Private' /proc/$(pidof razer-battery-tray)/smaps_rollup`

## Troubleshooting

- **Icon is gray:** the mouse is asleep or switched off. Move the mouse, then select **Refresh now**.
- **No mouse found:** make sure the wireless receiver (dongle) or the cable is connected. Then select **Refresh now**.
- **Linux, "Receiver not found" although it is plugged in:** the access rule did not apply yet. Unplug and replug the receiver, or restart.
  To see the reason, run `razer-battery-tray` in a terminal; it prints a message if it has no permission to open the device.
- **GNOME, no icon:** check that the AppIndicator extension is on (`gnome-extensions list --enabled`), then log out and back in.
- **Wrong or no reading with another Razer mouse:** your model may use a different protocol.
  Open an [issue](https://github.com/vlemish/simple-deathadderv3-battery-widget/issues) and include the model name.

## Uninstall

**Windows**
1. Right-click the icon. If **Start with Windows** is checked, click it to turn it off.
2. Select **Exit**.
3. Delete `razer-battery-tray.exe`.

**Linux**
1. In the icon's menu, turn off **Start on login** if it is checked, then select **Exit**.
2. Run `sudo dnf remove razer-battery-tray`.

## Build from source

Requires [Rust](https://rustup.rs/) (stable).

```
cargo build --release
```

Output: `target/release/razer-battery-tray` (`.exe` on Windows). `.cargo/config.toml` links the C runtime statically on Windows.

Linux release build and package, as the release workflow does it (works from Windows too, no C toolchain needed):

```
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
cargo install cargo-generate-rpm
cargo generate-rpm --target x86_64-unknown-linux-musl
```

Pushing a tag like `v0.2.0` runs `.github/workflows/release.yml`, which builds both and publishes a GitHub release.

## How it works

The app sends Razer's 90-byte HID feature report to the mouse's control interface (interface 0):
command `07 80` reads the battery level, and `07 84` reads the charging state.
It uses the same protocol as [OpenRazer](https://github.com/openrazer/openrazer).

| Folder | Contents |
|---|---|
| `src/common` | Protocol, app state and texts, icon drawing: shared by both platforms |
| `src/win` | Windows: HID access, tray icon, details panel, menu |
| `src/linux` | Linux: hidraw access, D-Bus client, tray icon and menu (StatusNotifierItem), notification, device events |
| `packaging/linux` | udev rule and app menu entry for the rpm |

## License

[MIT](LICENSE)
