<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Tray: Organize and search tray utilities by context"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Tray</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Tray/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Tray/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Tray/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Tray/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#set-up-a-context">Set up a context</a> &middot; <a href="#privacy-and-recovery">Privacy</a> &middot; <a href="#build-and-test">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Tray/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Tray is a searchable menu for utilities you choose. It adds **one icon of its own** to the Windows notification area. It does not read other apps’ tray icons, change Explorer, or hide, move or disable OS icons.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Tray/releases/latest/download/Tray-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Tray/releases/latest/download/Tray-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Tray/releases/latest/download/Tray-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Tray/releases/latest/download/Tray-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Tray** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Tray.exe`. Keep `rusty-tray-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Tray.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Tray-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Tray/releases/latest/download/SHA256SUMS.txt) from the same release.

## Set up a context

1. Extract the ZIP, run `Tray.exe` and select **Work**, **Gaming** or **Presentation**.
2. Choose **Add .exe…**, drop one local executable into the window, or use **Find tools → Scan now**. Check the full path, choose a unique name and tick one or more contexts before saving.
3. Switch contexts to change the quick-access list and Tray’s right-click menu. Switching does not launch or close anything. **All saved** searches across contexts without changing the menu.
4. Select **Show** to bring forward a matching window. If none is accessible, Tray offers to start the executable, showing the full path for confirmation. **Launch…** explicitly offers to start another instance. Check the file before accepting; a familiar name does not establish trust.
5. Select a row or **Edit** to change its name, repair a moved path, change memberships or remove the entry. Removing an entry never deletes a program.

**Hide to tray** leaves Tray running. Click its icon to search, or right-click to choose a context, show one of its utilities or exit. Windows may put the icon under the notification-area overflow arrow. Closing the window also exits. Tray attempts to restore its icon when the taskbar is recreated; if registration fails, use **Retry icon**.

| Shortcut in Tray | Action |
| --- | --- |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | Work / Gaming / Presentation |
| Ctrl+F, Esc | Focus search; clear a focused search |
| Enter in saved search | Show the first result |
| Ctrl+N | Choose an executable |
| F5 in Find tools | Refresh the scan |
| Ctrl+H / Ctrl+B | Hide to tray / toggle the sidebar |

## What Windows exposes

Discovery is on demand. It uses `EnumWindows` and process image paths for visible applications, a Tool Help process-name snapshot for familiar background utilities, and a small set of common installation paths. **Window**, **Process** and **Installed** describe evidence at scan time, not a guarantee that an app has a tray icon. Suggestions such as PowerToys for Work, Steam for Gaming and Magnifier for Presentation come from executable names. No scan results are saved unless you add an entry.

Show matches the saved path, not just the executable name. It asks Windows to restore/focus an accessible, visible top-level window on the current desktop. Protected apps, apps hosted by another process and hidden tray-only windows may not match. Windows may refuse a focus change. In that case use the app’s own icon or taskbar button. Starting an already-running app may open another instance; Tray cannot force an app to show its private UI.

Tray accepts ordinary drive-letter `.exe` paths on fixed or removable drives, not shortcuts, scripts, URLs, command lines or UNC paths. It starts the chosen file directly, with no arguments or elevation request. Packaged or elevated apps may need to be opened through Windows instead. Tray does not verify signatures or follow updates to moved executables.

## Privacy and recovery

Names, paths, memberships and active context are stored in `%LOCALAPPDATA%\Rusty\Tray.WinUI\tools.json`. The same directory holds appearance and session-lock files. This is local, unencrypted data. Tray does not collect window titles, inspect other programs’ memory, transmit data, install a service, register startup tasks or add global shortcuts. Programs you choose to launch operate independently. If the library cannot be read, fix it or move it aside before retrying; Tray will not silently replace it.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Tray.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyTray.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Tray.exe` in the build output. Keep `rusty-tray-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build and test

Windows 10/11, stable Rust (MSVC), Visual C++ build tools and the Windows SDK resource compiler are required to build. The native UI uses the vendored `pulse_ui`/eframe, with `windows-sys`, `rfd` and Serde. No separate runtime service is needed.

```powershell
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
.\release.ps1
```

The release script targets native x64 or ARM64 by default. The tests use synthetic paths and discovery records; they do not enumerate a live desktop or launch utilities.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
