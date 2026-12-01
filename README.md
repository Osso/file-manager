<div align="center">

<img src="assets/texplorer.png" alt="TExplorer Logo" width="92" height="92" />

# TExplorer

**Fast, GPU-accelerated Windows file explorer with built-in Disk Space Analyzer, instant `$MFT` search & encrypted P2P/SFTP/SMB transfers**  
Built natively in **Rust (Edition 2024)** and **GPUI (`gpui-kit`)** — zero Electron, zero WebView.

[![Latest Release](https://img.shields.io/github/v/release/Textic/TExplorer?style=flat-square&color=34d399)](https://github.com/Textic/TExplorer/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Textic/TExplorer/ci.yml?style=flat-square&label=CI)](https://github.com/Textic/TExplorer/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D7?style=flat-square)](#installation)
[![Rust](https://img.shields.io/badge/Rust-Edition%202024-orange?style=flat-square)](#building-from-source)
[![Downloads](https://img.shields.io/github/downloads/Textic/TExplorer/total?style=flat-square&color=50c0ff)](https://github.com/Textic/TExplorer/releases)
[![License: MIT](https://img.shields.io/github/license/Textic/TExplorer?style=flat-square)](LICENSE)

[Download Latest Release](https://github.com/Textic/TExplorer/releases/latest) ·
[Why TExplorer?](#why-texplorer) ·
[Features](#features) ·
[Installation](#installation) ·
[Shortcuts](#keyboard-shortcuts) ·
[Architecture](#architecture) ·
[Building from Source](#building-from-source)

</div>

---

<div align="center">
  <img src="assets/screenshots/home.png" alt="TExplorer Home View" width="100%" />
  <br />
  <sub><em>TExplorer Home view — Quick Access, live drive usage, Network (SMB / SFTP / FTP), P2P File Transfer, Disk Space Analyzer, and Live Inspector.</em></sub>
</div>

<br />
<table>
  <tr>
    <td width="50%">
      <img src="assets/screenshots/disk-analyzer.png" alt="Disk Space Analyzer with GPU Treemap" width="100%" />
      <br />
      <sub><em>Built-in Disk Space Analyzer — hybrid $MFT/parallel scan, GPU squarified treemap, real physical allocated size, Free Space &amp; Capacity.</em></sub>
    </td>
    <td width="50%">
      <img src="assets/screenshots/p2p-transfer.png" alt="Encrypted P2P File Transfer" width="100%" />
      <br />
      <sub><em>End-to-end encrypted P2P file &amp; folder transfer over LAN auto-discovery or Internet share tickets (iroh QUIC).</em></sub>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="assets/screenshots/quicklook.png" alt="Universal QuickLook Preview" width="100%" />
      <br />
      <sub><em>Instant Spacebar QuickLook — syntax-highlighted code, native WinRT PDF viewer, hardware video playback, GIF/WebP &amp; archive preview.</em></sub>
    </td>
    <td width="50%">
      <img src="assets/screenshots/dual-pane.png" alt="Dual-Pane Split View" width="100%" />
      <br />
      <sub><em>Dual-Pane split view (Ctrl+\ or F3), tabs, resizable Details columns, and live Inspector diagnostics.</em></sub>
    </td>
  </tr>
</table>

---

## Why TExplorer?

Instead of juggling Windows Explorer, a separate FTP/SFTP client, a LAN/Internet transfer app, an Everything-style search tool, and a WizTree-style disk analyzer, **TExplorer brings all three workflows into one fast, native Rust binary**:

| What you want to do | How TExplorer handles it |
| :--- | :--- |
| **1. Replace Windows Explorer with something fast & modern** | GPU-rendered **GPUI (DirectX 12)** UI at 60–144 FPS, **Instant Launch** via optional tray pre-warm, tabs & dual-pane split (`Ctrl+\` / `F3`), 100k+ item virtualization, native Windows shell icons & OLE drag-and-drop, **QuickLook** (`Space`), optional **Acrylic/Mica** backdrops, and reversible one-click `Win+E` / Default File Manager (`HKCU`, zero UAC). |
| **2. Transfer files across PCs, LAN, Internet, or servers** | Built-in **end-to-end encrypted P2P** (`iroh` QUIC) with automatic LAN peer discovery + Internet share tickets (live speed & ETA), native **SMB**, **SFTP** (auto `~/.ssh` keys + optional `sudo` root elevation), **FTP & FTPS**, plus a `1 MiB` streaming async copy/move queue with conflict resolution and Undo/Redo. |
| **3. Find huge files & reclaim disk space fast** | Built-in **Disk Space Analyzer** (hybrid `$MFT` + parallel Win32 scanner, interactive GPU **Treemap**, `Tree` / `Top Files` / `Extensions` views, real physical `Allocated` size for sparse/compressed/WOF files, `Free Space` & `Capacity` columns) paired with **`<10 ms` Global Search** (`Ctrl+K`, e.g. `size:>500mb ext:mp4;iso`). |

---

## Features

### 1. Fast, Modern Windows Explorer Replacement
- **GPU-Accelerated GPUI Renderer:** Smooth 60–144 FPS rendering with `1px` surface dividers, custom frameless titlebar, and zero Electron/WebView overhead.
- **Instant Launch & Single-Process Multi-Window:** Optional hide-to-tray (`Keep running in background`) and logon pre-warm (`--background`) keep a single warm DX12 context ready so pressing `Win+E` opens in milliseconds while freeing GPU thumbnail/icon textures when hidden.
- **Themes, Accents & Optional Windows Backdrops:** Automatic **System (Files)**, **Files Dark**, **Files Light**, and **Obsidian Dark** themes with selectable accents (*Files Blue*, *Files Cobalt*, *Files Mint*, *Obsidian Emerald*, *Obsidian Violet*, *Obsidian Mono*), plus optional **Acrylic**, **Mica**, **Mica Alt**, and **Transparent** window backdrops (Off by default) with a smooth **0%–100% Surface Opacity** drag slider.
- **Virtualized High-Scale Lists:** Engineered for **100,000+ items** with off-thread sorting, zero-allocation live filtering, `O(1)` status bar totals, resizable/responsive Details columns, rubber-band marquee selection, and **Details / Grid / Compact** view modes.
- **Tabs, Dual-Pane Split & Session Restore:** Scrollable tabs (`Ctrl+T` / `Ctrl+W`), independent per-tab Dual-Pane split (`Ctrl+\` or `F3`), live window-size inheritance for new windows, and automatic restoration of tabs, splits, and multi-monitor window bounds on startup.
- **Native Windows Icons & Customizable Sidebar:** Real Windows shell icons for files (`.dll`, `.exe`, `.lnk`, `.pdf`, `.zip`, etc.) while keeping crisp vector folder icons by default — with an Appearance setting to switch to **System (+ Windows Folders)** or **Minimal** icons. Collapse, hide, or drag-to-reorder sidebar sections (*Quick Access*, *Pinned*, *Drives*, *Network*, *Linux / WSL*).
- **Universal QuickLook (`Space`) & Live Inspector (`Alt+P`):**
  - **Native Multi-Page PDF Viewer:** Powered by Windows WinRT `Windows.Data.Pdf` (zero external DLLs) with page navigation (`←`/`→`, `PgUp`/`PgDn`, scroll wheel), page caching, and zoom (`Fit`–`200%`) across local, archived, and remote PDFs.
  - **Built-In Video Player & Animated Media:** Hardware-friendly video playback with timeline scrubbing and volume/mute persistence (`K` / `M`), plus native multi-frame **GIF & WebP** animations.
  - **Code, Markdown, Archives & Diagnostics:** Syntax-highlighted source code, rendered Markdown, live preview of files inside archives without extracting, Windows **Restart Manager** file-lock detection (shows locking processes & PIDs), and streaming **SHA-256 & MD5** checksum verification.
- **Native Windows Shell Integration:**
  - **Bidirectional Windows OLE Drag & Drop:** Drag files/folders straight from **WinRAR**, **7-Zip**, Windows `.zip` folders, or Explorer into TExplorer — and drag out into **Chrome**, **Edge**, **Discord**, **VS Code**, Desktop, or Explorer with native Shell icons.
  - **Seamless Interoperability:** Native `CF_HDROP` clipboard, COM STA thumbnails, automatic **UAC elevation fallback (`IFileOperation`)** for protected folders (`C:\Program Files`, etc.), on-demand Windows context menu (`Shift+Right Click`), WSL distro detection, and de-elevated terminal/editor launches.
  - **Reversible Default File Manager & `Win+E`:** Per-user `HKCU` registration (zero UAC), configurable `Win+E` behavior (**New Window** vs **New Tab**), automatic `explorer.exe` delegation for Control Panel/system CLSIDs, and one-click restoration.

### 2. File Transfers: Encrypted P2P (`LAN` + `Internet`), Network Drives & Async Queue
- **End-to-End Encrypted P2P (`iroh` QUIC):** Send and receive files or entire folders over **LAN (automatic local peer discovery)** or **Internet (encrypted share tickets)** directly from TExplorer — with real-time transfer throughput, ETA, and native file/folder pickers.
- **SMB, SFTP, FTP & FTPS Clients:**
  - Save and browse remote servers and Windows shared folders directly from the `Network` sidebar with a **live green connected status dot** across every protocol (including passive local SMB session detection via `WNetOpenEnumW`).
  - **Instant `<1 ms` view switching** into SMB/remote folders (directory watchers and network I/O run strictly off the UI thread).
  - **Clean Force Disconnect:** Right-click any active connection in `Network` — or the folder background inside any SMB share — to release watchers, leave open share tabs, and flush both `\\server\share` and `\\server\IPC$`.
  - **Independent `Auto-connect` & `Save password` Toggles:** Enabled by default for convenience; switch `Auto-connect` to **Manual** on expiring/corporate accounts so TExplorer never auto-authenticates on startup or accidental click, and toggle `Save password` independently between **Windows Credential Manager** and RAM-only session credentials.
  - **SSH / SFTP Power Features:** Automatic `~/.ssh/config` + `~/.ssh/id_*` key detection, custom key picker, SSH terminal launcher, and optional **SFTP `sudo` root elevation** (`NOPASSWD` and `sudo -S`).
- **Async File Operations Queue (`texplorer-ops`):** `1 MiB` streaming copy/move queue with real-time EMA throughput, interactive conflict resolution (*Overwrite*, *Skip*, *Keep Both*, *Apply to all*), atomic same-volume moves, and full **Undo/Redo**.

### 3. Disk Space Analyzer & Instant `$MFT` Global Search
- **Built-In Disk Space Analyzer (`texplorer-disk`):**
  - **Hybrid High-Speed Scanner:** Streams trees directly from the in-RAM **`$MFT` Index Service**, reads raw NTFS `$MFT` directly when elevated, or falls back to multi-threaded Win32 `FileFullDirectoryInfo` parallel traversal — scanning individual drives, arbitrary folders, or **All Drives (`This PC`)**.
  - **Interactive GPU Squarified Treemap:** Dynamically themed treemap with extension color legend, synchronized hover/selection with the tree, double-click zoom-in, and breadcrumb zoom-out.
  - **Three Dedicated Views (`Tree` · `Top Files` · `Extensions`):** Virtualized tree table showing real OS disk usage percentages (traffic-light bars on `This PC` & drives, `% of Parent` on subfolders/files), `Total Size`, **true physical `Allocated` bytes on disk** (accurately handling sparse files, NTFS compression, WOF/CompactOS streams, resident small files, and OneDrive cloud placeholders), plus dedicated **`Free Space`** and **`Capacity`** columns when scanning drives or `This PC`.
  - **Instant Cleanup Actions:** Soft-delete directly to the Recycle Bin (`Del`), reveal items in TExplorer, live name/extension filter, and an **Access Denied** filter pill.
- **Instant Global Search (`Ctrl+K`) & Live Folder Sizes:**
  - **Read-Only NTFS `$MFT` + USN Journal Service (`texplorer-mft` / `texplorer-service`):** Optional read-only Windows service (`GENERIC_READ`, zero disk writes, index stored purely in RAM) for **`<10 ms` Everything-style queries** (`ext:rs;toml`, `size:>10mb`, `dir:`, `file:`, `!exclude`, `/regex/`) and instant recursive folder sizes.
  - **Zero-Config Parallel Fallback:** Automatically switches to multi-threaded `rayon` traversal when the service is not installed or on non-NTFS / network drives.

### 4. Power-User Toolkit
- **Transparent Archive VFS:** Browse `.zip`, `.7z`, `.tar`, and `.tar.gz`/`.tgz` as normal folders, drag items out to extract, or compress selections to `.zip`.
- **Bulk Rename (`Ctrl+Shift+R`):** Literal or Regex (`$1`, `$2`) replacement, templates (`{name}`, `{ext}`, `{n:03}`, `{date}`), casing rules, collision detection, and atomic execution with full **Undo/Redo**.
- **Group into New Folder:** Select multiple files/folders and wrap them cleanly into a new directory with full **Undo/Redo** support.
- **Command Palette (`Ctrl+Shift+P`):** Keyboard launcher for navigation, Disk Space Analyzer, layouts, archives, themes, services, and tools.

---

## Installation

### Quick Install (PowerShell)

```powershell
irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1 | iex
```

[`install.ps1`](install.ps1) fetches the latest GitHub Release, **verifies its SHA-256 checksum against `SHA256SUMS.txt`**, and launches the Windows installer.

<details>
<summary><strong>Installer options (silent install, portable binary, specific version)</strong></summary>

```powershell
# Silent install (auto-launches TExplorer when done)
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1))) -Silent

# Download & verify the portable binary into %LOCALAPPDATA%\TExplorer\texplorer.exe
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1))) -Portable

# Pin a specific release tag
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1))) -Version v0.10.5
```

</details>

### Manual Download

Download directly from [**GitHub Releases**](https://github.com/Textic/TExplorer/releases/latest) *(also works on machines where Group Policy restricts PowerShell)*:

| Package | File | Best For |
| :--- | :--- | :--- |
| **Windows Installer** *(Recommended)* | `texplorer-vX.Y.Z-windows-x86_64-setup.exe` | Full setup with optional Default Explorer, `Win+E`, Instant Launch pre-warm, `$MFT` Service, and Start Menu shortcuts |
| **Portable Binary** | `texplorer-vX.Y.Z-windows-x86_64.exe` | Standalone single executable with zero installation |

> **Pure-Rust Native Auto-Updater:** TExplorer checks GitHub Releases automatically, verifies downloads against `SHA256SUMS.txt` and PE headers, and updates natively in Rust (zero `powershell.exe` or `.ps1` scripts — works cleanly even on machines where Group Policy restricts PowerShell), automatically reopening with your previous tabs intact.
>
> **Safe & Reversible:** Setting TExplorer as your default file manager modifies only per-user `HKCU\Software\Classes` keys. Restore original Windows Explorer anytime from **Settings**, via `texplorer.exe --restore-explorer`, or automatically on uninstall.

---

## Keyboard Shortcuts

<details open>
<summary><strong>Navigation & Layout</strong></summary>

| Shortcut | Action |
| :--- | :--- |
| `↑` / `↓` | Move selection up / down |
| `→` / `Enter` | Enter selected folder or archive (`Enter` also opens files) |
| `←` | Go back in history (or up to parent folder) |
| `Backspace` / `Alt+Up` | Go up to parent directory |
| `Alt+Left` / `Alt+Right` | Navigate Back / Forward (also supported on mouse side buttons) |
| `Ctrl+T` / `Ctrl+W` | New tab / Close tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous tab |
| `Ctrl+\` or `F3` | Toggle Dual-Pane split view |
| `Tab` / `Ctrl+Shift+S` | Switch active split pane |
| `Ctrl+L` / `Alt+D` | Focus & edit address bar |
| `Ctrl+F` | Focus inline folder filter |
| `Ctrl+B` / `Alt+P` | Toggle Sidebar / Preview & Inspector |
| `Ctrl+H` | Toggle hidden files |
| `F5` / `Ctrl+R` | Refresh active pane (or rescan Disk Space Analyzer) |
| `Ctrl+,` | Open Settings |
| `Ctrl+Q` | Quit TExplorer (even when Hide to Tray is enabled) |

</details>

<details>
<summary><strong>Selection & QuickLook</strong></summary>

| Shortcut | Action |
| :--- | :--- |
| `Shift+↑` / `Shift+↓` | Extend selection one item up / down |
| `Ctrl+Shift+↓` / `Shift+End` | Select everything from current item to the bottom |
| `Ctrl+Shift+↑` / `Shift+Home` | Select everything from current item to the top |
| `Home` / `End` / `PgUp` / `PgDn` | Jump to top, bottom, or page up/down |
| `Ctrl+A` | Select all items in active pane |
| `Space` | Toggle QuickLook preview (`↑`/`↓` steps between files) |
| `←` / `→` / `PgUp` / `PgDn` *(QuickLook PDF)* | Previous / Next PDF page |
| `K` / `M` / `←` / `→` *(QuickLook Video)* | Play/Pause, Mute, Seek `-5s` / `+5s` |

</details>

<details>
<summary><strong>Search, Disk Space & File Operations</strong></summary>

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+K` | Global File Search (Instant `$MFT` or parallel fallback — supports `size:>10mb`, `ext:`, `dir:`, `file:`, `/regex/`) |
| `Ctrl+Shift+P` | Open Command Palette (launch Disk Space Analyzer, P2P Transfer, themes, and tools) |
| `Ctrl+Shift+R` | Bulk Rename selected items |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / Cut / Paste (`CF_HDROP` interoperable) |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo file operations, Group into Folder & Bulk Rename |
| `Ctrl+Shift+N` / `F2` | New folder / Rename selected item |
| `Del` / `Shift+Del` | Move to Recycle Bin / Delete permanently |
| `Shift+Right Click` | Open native Windows Shell context menu |

</details>

---

## Architecture

TExplorer is organized as a modular **9-crate Rust workspace**:

| Crate | Responsibility |
| :--- | :--- |
| [`texplorer-app`](crates/texplorer-app) | GPUI desktop UI, themes/backdrops, Disk Space Analyzer view, QuickLook/Inspector decoders, and pure-Rust GitHub self-updater |
| [`texplorer-core`](crates/texplorer-core) | Domain models (`FileEntry`, `Location`, `PaneModel`, `SelectionSet`), sorting, network profiles, settings, and multi-monitor session persistence |
| [`texplorer-disk`](crates/texplorer-disk) | Arena-backed `DiskTree` with instant bottom-up rollups, GPU squarified `TreemapLayout`, and hybrid `$MFT`/Win32 parallel scanner |
| [`texplorer-platform`](crates/texplorer-platform) | Windows OS layer: Acrylic/Mica backdrops, Win32 System Tray, WinRT PDF renderer, Media Foundation video player, bidirectional OLE drag & drop, COM Shell thumbnails, SMB WNet sessions, Credential Manager, Restart Manager locks, single-instance IPC, and `Win+E` hook |
| [`texplorer-vfs`](crates/texplorer-vfs) | Local & archive virtual filesystem (`.zip`, `.7z`, `.tar`, `.tar.gz`), parallel search fallback, recursive folder sizes, and streaming `SHA-256`/`MD5` hashing |
| [`texplorer-net`](crates/texplorer-net) | SFTP (`russh-sftp` + `~/.ssh/config`), FTP/FTPS (`suppaftp`), and end-to-end encrypted LAN/Internet P2P (`iroh` QUIC) |
| [`texplorer-ops`](crates/texplorer-ops) | Async streaming copy/move transfer queue, conflict resolution, atomic Bulk Rename, and Undo/Redo history |
| [`texplorer-mft`](crates/texplorer-mft) | Read-only NTFS `$MFT` parser (with real physical allocated/sparse/compressed/WOF sizes), USN Change Journal live watcher, Everything-style query engine, and Named Pipe IPC protocol |
| [`texplorer-service`](crates/texplorer-service) | Optional read-only Windows background service hosting the live in-RAM NTFS `$MFT` index |

---

## Command-Line Flags

| Flag | Behavior |
| :--- | :--- |
| `texplorer.exe <path>` | Open folder in running instance (or start a new window) |
| `texplorer.exe --select <file>` | Open parent folder and highlight `<file>` |
| `texplorer.exe --new-window` (`-n`) | Open a new window (reuses the warm process when running) |
| `texplorer.exe --background` | Start pre-warmed in the System Tray with zero visible window (Instant Launch) |
| `texplorer.exe --enable-default-explorer` | Register TExplorer as default per-user file manager (`HKCU`) |
| `texplorer.exe --enable-default-explorer-win-e` | Register as default file manager and intercept `Win+E` |
| `texplorer.exe --restore-explorer` | Restore original Windows Explorer associations immediately |

---

## Building from Source

### Prerequisites
- **Windows 10 / 11 (x64)**
- **Rust toolchain** (Edition 2024, MSVC target `x86_64-pc-windows-msvc`)
- **Inno Setup 6** *(optional, only required to build the Windows `.exe` installer)*

### Commands

```powershell
# Fast CI-profile lint & test verification
cargo clippy --workspace --all-targets --locked --profile ci -- -D warnings
cargo test --workspace --locked --profile ci

# Run the desktop application in development mode
cargo run -p texplorer-app

# Build optimized release binaries
cargo build --release -p texplorer-app -p texplorer-service --locked
```

---

## Contributing

Bug reports, feature requests, and pull requests are welcome! Before opening a PR, please ensure `cargo clippy --workspace --all-targets --locked --profile ci -- -D warnings` and `cargo test --workspace --locked --profile ci` pass cleanly.

## License

Licensed under the **MIT License** — see [LICENSE](LICENSE) for details.
