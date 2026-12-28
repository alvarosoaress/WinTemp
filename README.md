# Monitor de Barra

A portable Windows app that shows GPU temperature, CPU temperature (optional), and current
weather in a compact strip on the taskbar. When the taskbar has no room, the data moves to
tray icons.

Settings live in a separate panel that opens on demand in its own process. The interface
starts in English and can be switched to Brazilian Portuguese in the settings.

[Privacy](docs/PRIVACY.md) · [Architecture](docs/ARCHITECTURE.md) ·
[Testing](docs/TESTING.md) · [Uninstall](docs/UNINSTALL.md) ·
[Performance](docs/PERF.md)

## Screenshots

The images below are from an earlier build with the interface in Brazilian Portuguese. The
current version starts in English and lets you switch languages.

| Taskbar strip | Settings panel, light theme |
|---|---|
| ![Taskbar strip](docs/screenshots/strip.png) | ![Panel tab, light theme](docs/screenshots/panel-light.png) |

| Settings panel, dark theme | Weather tab |
|---|---|
| ![Panel tab, dark theme](docs/screenshots/panel-dark.png) | ![Weather tab with manual location and current weather](docs/screenshots/climate.png) |

![System tab with appearance, startup, CPU temperature, and indicator position](docs/screenshots/system.png)

## Features

### Taskbar strip

- Shows GPU, CPU, and weather in the order you choose, with separators between indicators.
- Each indicator can be shown or hidden.
- Built-in vector icons for GPU and CPU: card, fan, processor, circuit, thermometer, or no
  icon. Weather can use the automatic condition icon or no icon.
- Text color changes with temperature: attention at 80 °C and danger at 90 °C.
- Without a valid reading, the strip shows `—`, and the tooltip explains why. The app never
  invents a value or shows `0 °C`.
- When space gets tight, the strip falls back to a compact mode without the `GPU` and `CPU`
  labels.
- Left-click a segment to open the matching panel tab: GPU and CPU open **Panel**; weather
  opens **Weather**.
- Drag the strip with the left mouse button to move it. The distance is saved in DIP per
  monitor.
- Right-click opens a menu with **Open settings**, **Refresh now**, **Reset position**, and
  **Exit**.
- Hovering shows a tooltip with the full reading, update time, and a warning when weather
  data is stale.

### Tray and fallback

- After 3 seconds without taskbar space, the strip hides and fallback icons appear.
- Fallback can show one numeric icon per visible indicator or a single icon with the
  hottest reading.
- Automatic return to the taskbar requires 3 valid readings in the same mode spanning at
  least 10 seconds.
- **Tray icons** mode stays active until you choose **On the taskbar**. Switching back brings
  the strip back immediately on the selected monitor if there is room.
- Left-clicking the main tray icon opens the panel. Its context menu has **Open settings**,
  **GPU**, **CPU**, **Weather**, **Refresh now**, and **Exit**; the three indicators are
  checkable items.
- Only one main instance runs per session. Opening the app again brings the panel to the
  front.

### Settings panel

The panel has three tabs.

**Panel**

- Preview of the taskbar strip.
- Indicator list with current value and state, order buttons, and visibility switches.
- Sensor interval: 2, 5, or 10 seconds.
- Weather interval: 15, 30, or 60 minutes.
- **Refresh now** button and `F5` shortcut.
- Weather has a 5-minute cooldown between manual refreshes. During the cooldown, the
  button stays enabled, shows the countdown beside it, and still refreshes sensors when
  clicked.

**Weather**

- Card with current condition, temperature, location, last update time, and a retry button
  when data is unavailable.
- IP location: providers are only queried after you choose **Detect by IP** and confirm
  **Detect**.
- Manual location: city search by name with at least 3 characters. Use the arrow keys to
  pick a result and `Enter` to confirm.
- Option to clear the current location, with confirmation.
- Attribution links for the data sources and services used.

**System**

- Window theme: Light, Dark, or System.
- Language: English or Português (Brasil).
- GPU, CPU, and weather icons, each option with a preview.
- **Start with Windows**: writes the startup entry to the current user's registry.
- **CPU temperature**: install, remove, or retry the optional helper.
- **Indicators position**: choose the monitor and **On the taskbar** or **Tray icons**; also
  choose the fallback style.
- **Open logs**, **Privacy** button, and attribution links.

### Language

- English is the default, including for older configuration files without a language field.
- Brazilian Portuguese can be enabled in **System → Appearance → Language**.
- The choice applies to the panel, strip, tray, context menus, tooltips, weather, city
  search, and error messages. The app updates these parts without restarting.
- The choice is saved in `config.json` as `"language": "en"` or `"language": "pt_br"`.
- City search sends `language=en` or `language=pt` to Open-Meteo.

### Taskbar position and monitors

- In **System → Indicators position → Monitor**, choose **Primary** or any detected monitor.
- If the selected monitor is disconnected or has no taskbar, the panel warns you and the
  strip uses the primary monitor. The saved choice is kept for when the monitor returns.
- Right-click the strip and choose **Reset position** to snap it back next to the tray.
- On vertical taskbars or unsupported orientations, the app uses tray icons.

### Weather and location

- Uses the public Open-Meteo API with no API key.
- Manual location stores the chosen city's name, coordinates, time zone, and country.
- IP location is optional and requires explicit consent. The app queries `ipwho.is`, with
  fallback to `ipdata.free` and `freeipapi.com`.
- With no location set, the app contacts no IP provider.
- Weather is cached locally and failures use backoff. The IP address is never written to
  logs.

### CPU helper and PawnIO (optional)

GPU and weather work without the helper. Without it, CPU shows `—` and the panel explains
that the helper is not installed.

- **Enable:** in **System**, click **Enable CPU reading**. The app requests UAC and runs
  `monitor-de-barra.exe --cpu-setup`.
- If PawnIO is missing, `winget` installs the official `namazso.PawnIO` package. The helper
  and modules are copied to `%ProgramFiles%\Monitor de Barra\cpu-helper`.
- The `MonitorDeBarraCpu` service runs as `LocalSystem`, starts with Windows, and publishes
  CPU temperature every 3 seconds.
- **Remove:** in **System**, click **Remove helper** and confirm. The app requests UAC and
  runs `monitor-de-barra.exe --cpu-remove`. The service and helper folder are removed; the
  PawnIO driver stays installed.
- To remove PawnIO afterwards, run `winget uninstall --id namazso.PawnIO --exact` if no
  other program depends on it.
- PawnIO is a third-party kernel driver. The redistributed modules are in `helper\pawnio\`
  with `COPYING` and `NOTICE.md`.
- Diagnostics, exit codes, and manual removal: [docs/UNINSTALL.md](docs/UNINSTALL.md).

### Privacy

- No account, telemetry, analytics, or history.
- Configuration, weather cache, and logs live in `%LOCALAPPDATA%\MonitorDeBarra`.
- The panel does not read disk, registry, or network. It talks to the main process over a
  named pipe restricted to the current user.
- The full list of network calls and how to delete each piece of data is in
  [docs/PRIVACY.md](docs/PRIVACY.md).

## Requirements

- Windows 11 x64. Target: 24H2, 25H2, and 26H2; validated on Windows 11 Pro build 26300
  (26H2).
- A Direct3D 11 display driver for the panel. The strip and tray icons use Direct2D in
  software mode (WARP) in the main process.
- Windows 10 22H2 x64 has a fallback path in the code but is not validated; the taskbar
  strip is not guaranteed there.
- The package is a portable zip. There is no installer and no WebView2, .NET, Electron,
  HTML, CSS, JavaScript, or npm.
- Normal use does not require administrator rights. Only installing or removing the CPU
  helper requests UAC.

## How to use

### 1. Get the app

Download the release zip or build the package locally:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build.ps1
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

The packaging script creates `dist\monitor-de-barra-v0.1.0-win-x64.zip`. Main contents:

```text
monitor-de-barra.exe       main process (native Win32)
monitor-de-barra-ui.exe    settings panel (GPUI, opened on demand)
monitor-cputemp.exe        optional CPU temperature helper
pawnio\                    AMDFamily17.bin, IntelMSR.bin, COPYING, and NOTICE.md
licenses\                  third-party licenses and INDEX.md
README.md, LICENSE, THIRD-PARTY-NOTICES.md
docs\                      technical docs, privacy, testing, and screenshots
```

### 2. Extract and run

1. Extract the zip into a folder of your choice.
2. Keep the three executables and the `pawnio\` folder together.
3. Run `monitor-de-barra.exe`.

Without arguments, the app starts in the background and opens the panel. Available flags:

```text
--hidden                       start without opening the panel
--autostart                    start without the panel; used by Start with Windows
--tab painel|clima|sistema     choose the initial panel tab
--cpu-setup                    install the CPU helper (internal, requests UAC)
--cpu-remove                   remove the CPU helper (internal, requests UAC)
```

Do not run `monitor-de-barra-ui.exe` directly. It only connects to the main process; without
it, a warning appears and the process exits.

The executables are unsigned in this version. SmartScreen may show a warning on first run.

### 3. First run

- The first time, the panel opens on the **Weather** tab because no location is set.
- Choose **Detect by IP** and confirm **Detect**, or choose **Choose city** and type at
  least 3 characters of the city name.
- Once a location is set, later openings start on the **Panel** tab.
- Weather updates every 30 minutes by default. **Refresh now** and `F5` refresh GPU and CPU
  immediately and try weather while respecting the 5-minute cooldown.

### 4. Panel shortcuts

- `Tab` and `Shift+Tab`: move between controls.
- Arrow keys: change tabs and segmented options.
- `Enter` or `Space`: activate the focused control.
- `Ctrl+1`, `Ctrl+2`, `Ctrl+3`: open the Panel, Weather, and System tabs.
- `F5`: refresh sensors and try to refresh weather.
- `Esc` or the Close button: close the panel and end the interface process.

The panel has no minimize button. Clicking outside does not close it. If the shell forces
minimization, such as `Win+D`, the panel closes. The initial size is 600×680 DIP and the
minimum is 520×560 DIP.

### 5. Change the language

1. Open the panel.
2. Go to **System → Appearance → Language**.
3. Choose **Português (Brasil)** or **English**.

The change is saved and applied immediately.

### 6. Start with Windows

Enable **Start with Windows** in **System**. The app writes the current user's registry
entry and starts with `--autostart`, without opening the panel.

### 7. Update or remove

- **Update:** close the app, replace the files with the new version, and open it again.
  There is no installer or folder migration.
- **Remove the app:** close the app, delete the extracted folder, and remove
  `%LOCALAPPDATA%\MonitorDeBarra` if you want to delete its data. If the CPU helper is
  installed, remove it from the panel first or follow
  [docs/UNINSTALL.md](docs/UNINSTALL.md).

## Build from source

Build requirements:

- Rust 1.101.0, pinned in `rust-toolchain.toml`, with `rustfmt` and `clippy`.
- MSVC x64 toolchain.
- Windows SDK 10 with `fxc.exe` to build the GPUI panel in release mode.

If `fxc.exe` is not on `PATH`, set its path:

```powershell
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
```

Repository scripts:

```powershell
# fmt, clippy, workspace tests, and release build; stops at the first failure.
powershell -ExecutionPolicy Bypass -File scripts/build.ps1

# Builds dist\stage and creates dist\monitor-de-barra-v0.1.0-win-x64.zip.
powershell -ExecutionPolicy Bypass -File scripts/package.ps1

# Safe smoke test in fake mode with a temporary folder: strip, panel, job object, exit.
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1

# Release performance run. -Fake is optional; -ConfigDir isolates the configuration.
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -ConfigDir "$env:TEMP\mdb-perf"
```

### Demo mode

Set `MONITOR_DE_BARRA_FAKE=1` to use fake data: GPU 45 °C, CPU 52 °C, and weather 28 °C,
with no network. Use `MONITOR_DE_BARRA_CONFIG_DIR` to point to a temporary folder. In this
mode the app does not change the real registry.

```powershell
$env:MONITOR_DE_BARRA_FAKE = '1'
$env:MONITOR_DE_BARRA_CONFIG_DIR = "$env:TEMP\mdb-demo"
.\target\release\monitor-de-barra.exe
```

## Repository layout

```text
crates\core\       domain, configuration, persistence, weather, sensors, panel protocol
crates\app\        main Win32 process, tray, strip, coordinator, weather worker
crates\ui\         GPUI settings panel and interface strings
crates\cputemp\    CPU temperature helper and PawnIO service
docs\              architecture, privacy, testing, performance, uninstall, screenshots
scripts\           build, packaging, smoke, performance measurement, utilities
helper\pawnio\     redistributed PawnIO modules and license notices
```

## Tests and validation

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
```

The smoke test uses the release build and a temporary folder. It checks the strip, opening
and closing the panel, the job object when the main process exits, and graceful shutdown.

The full test matrix, items covered by fakes, and pending manual validations are in
[docs/TESTING.md](docs/TESTING.md).

## Known limitations

- **Intel GPUs are not supported.** Readings use D3DKMT for NVIDIA and AMD when the driver
  publishes temperature, with NVML as a fallback on NVIDIA. Intel GPUs show `—`.
- **CPUs outside the PawnIO modules show `—`.** The included modules cover AMD Zen
  (`AMDFamily17.bin`) and Intel (`IntelMSR.bin`). Intel CPU readings are implemented but
  have not been validated on hardware on this machine.
- **Windows 10 22H2 is unconfirmed.** A fallback path exists, with no strip guarantee and no
  validation in a VM or real PC.
- **Vertical taskbars, Start11, and ARM64 are out of scope for this version.** On vertical
  taskbars or unsupported orientations, the app uses tray icons. There is no ARM64 build.
- **Monitor identity uses `\\.\DISPLAYn`.** Cable, port, driver, or topology changes can
  make Windows reassign that name. If the monitor or saved positions point to another
  display, select the monitor again in **System → Indicators position → Monitor**.
- **Pending manual validation:** real helper install and removal with UAC and `winget`,
  Explorer restart, live suspend and resume, 150% DPI, two monitors with different DPI, live
  secondary taskbar, refresh rate other than 180 Hz, a real light taskbar theme, live High
  Contrast, and Narrator with audio.
- **GPUI is pinned to `=0.3.0`.** The panel uses the official `gpui` and `gpui_platform`
  0.3.0 crates without forks. The panel process only exists while the window is open.
- **Resource use:** the main process measured 8.07–8.46 MB private bytes, 31.4–33.0 MB
  working set, and 0.54–0.77% of one core at idle. The panel measured 75.4–76.0 MB private
  bytes and 57.2–59.0 MB working set. Numbers, causes, and options are in
  [docs/PERF.md](docs/PERF.md).
- **Unsigned binaries** in this version.
- **Open-Meteo:** the free plan is intended for non-commercial use.
- **No installer.** Updating over an existing version means replacing the files while the
  app is closed.

## Troubleshooting

- **CPU shows `—`:** the CPU helper is not installed or the processor is unsupported. Open
  **System → CPU temperature** to see the reason and install it.
- **GPU shows `—`:** the driver did not publish temperature, or the GPU is Intel, which is
  not supported.
- **Weather is missing:** set a location in the **Weather** tab. If a location is already
  set, check your connection and use **Refresh now**.
- **The strip disappeared:** the app may have switched to tray fallback. Click the tray
  icon or choose **On the taskbar** in **System → Indicators position**.
- **The panel does not open:** check that the main `monitor-de-barra.exe` process is running.
  The panel does not work on its own.
- **SmartScreen warning:** the binaries are unsigned. Confirm that you downloaded the zip
  from the correct source before running it.

## License

Original code is licensed under MIT (`LICENSE`).

Third-party components and attributions are listed in `THIRD-PARTY-NOTICES.md`: GPUI and
gpui_platform 0.3.0 and the adapted `input.rs` example (Apache-2.0), PawnIO modules
(LGPL-2.1-or-later, with `pawnio\COPYING` and `pawnio\NOTICE.md`), supporting Rust crates,
and data from Open-Meteo (CC BY 4.0), GeoNames, and ipdata.co.
