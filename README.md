<p align="center">
  <img src="docs/hero.png" alt="iCPU and More, with the widget listing the programs that use the most CPU, memory and GPU" width="100%">
</p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Download%20for%20Windows-1f9fb0?style=for-the-badge" alt="Download for Windows" height="36"></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20and%2011-1b6470?style=flat-square&labelColor=30363d" alt="Windows 10 and 11">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-1b6470?style=flat-square&labelColor=30363d" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/Built%20with-Tauri%20and%20Rust-1b6470?style=flat-square&labelColor=30363d" alt="Built with Tauri and Rust">
</p>

<p align="center">
  <a href="#what-it-shows">What it shows</a> ·
  <a href="#installing">Installing</a> ·
  <a href="#using-it">Using it</a> ·
  <a href="#what-can-be-closed">What can be closed</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#building">Building</a>
</p>

This small desktop widget shows what is using your CPU, memory and GPU. It groups processes by program, keeps everything Windows needs out of reach, and closes the rest when you ask it to. It never connects to the internet itself.

## What it shows

| On the widget | What it is |
|:--|:--|
| **CPU, memory, GPU** | How busy each one is, and the program using the most. A figure turns yellow at 75% and red at 90%, and you can change both. |
| **Programs** | Everything you can close, grouped by name |
| **Needs admin** | Services and programs that Windows won't let an ordinary program close. You can look but not close. |
| **System Essentials** | One row for everything Windows needs. It can't be opened or closed. |
| **Slow moments** | Times the PC slowed down, and what was busiest |

### Close one PID, or all of them

Open a program to see its PIDs. Closing takes a one-second hold, so a stray click can't do it.

<img src="docs/closing.png" alt="The open list with node's four PIDs, beside the same list asking whether to close one of them" width="100%">

### Out of the way until you need it

The widget fades while your mouse is somewhere else. With Click thru on, clicks go to whatever is behind it.

<img src="docs/views.png" alt="The standard view, beside the one-line Glance view at full strength and faded" width="100%">

### Ten themes, each in dark and light

<img src="docs/themes.png" alt="Six of the themes: Voltage, Violet Hour, Clean Slate, Molten, Abyss and Deep Navy" width="100%">

### Settings for the rest

Choose which figures show and in what order, how faint the widget gets, and where it sits on your screen.

<img src="docs/settings.png" alt="The Widget page in Settings" width="100%">

<sub>The pictures show the app's own windows with made-up figures.</sub>

## Installing

You need 64-bit Windows 10 or 11. It has been tested on Windows 11 only.

1. Download `iCPU.and.More.setup.exe` from the [latest release](../../releases/latest).
2. To check your download, open PowerShell in its folder and run this. The result should match the SHA-256 posted beside the download.

   ```powershell
   Get-FileHash "iCPU.and.More.setup.exe"
   ```

3. Run it.

> [!NOTE]
> The installer isn't signed, so Windows may say "Windows protected your PC". Choose "More info", then "Run anyway".

It installs for your account only and doesn't need an administrator. The app uses Microsoft Edge WebView2, which Windows 11 already has. If yours is missing, the installer runs Microsoft's own setup for it, which needs the internet.

The first start can take 10 to 20 seconds on a busy PC. Later starts take a few seconds.

To remove the app, use Windows Settings, then Apps. Your settings and slow moments stay unless you tick "Delete the application data".

## Using it

| To do this | Do this |
|:--|:--|
| Open the list | Click CPU, Memory or GPU. The list is sorted by the one you clicked. |
| See a program's PIDs | Click the program |
| Close one PID | Point at it, click Close, then hold "Hold to close" for one second |
| Close all of a program's PIDs | Open the program, click "Close all", then hold the button |
| Move the widget | Drag it, or choose a corner under Position in the menu |
| Click what's behind it | Turn on "Click thru" in the menu. Clicks then go through the widget. Hold Ctrl over it to click, right-click or drag the widget itself. |
| Open the menu | Right-click the widget or the tray icon |
| Hide or show it | Click the tray icon |
| Change settings | Choose Settings in the menu |
| Stop it | Choose "Quit iCPU and More" in the menu |

The menu changes most things straight away:

| In the menu | What it does |
|:--|:--|
| Show | Standard view, or Glance view with the figures on one line. The emblem and the busiest programs can be hidden. |
| Theme | Ten themes, in dark or light |
| Position | In front of other windows, normal or behind them, and pinned to a corner or where you drag it |
| Size, Opacity | How big it is, and how solid it is while you use it |
| Inactive fade | How faint it gets when the mouse has been away for 5 seconds. The mouse brings it back. |
| Edit layout | The order of CPU, Memory and GPU, and which of them show |
| Lock position, Lock layout | Stop either one changing by accident |

With Click thru on, the widget stays faint until you hold Ctrl over it. A question about closing something is always solid.

Settings has all of these, plus the seconds before it fades, the warning levels and "Start with Windows".

## What can be closed

A program can be closed only if all of these are true:

- It runs under your account, and not as administrator.
- It isn't in the Windows folder, apart from a short list of tools such as Notepad and PowerShell.
- It isn't a service, and Windows doesn't mark it as critical.
- Windows let the app check all of this.

Anything that fails a check goes in Needs admin or System Essentials.

> [!IMPORTANT]
> "Safe to close" means Windows keeps working. Closing a program still stops what it was doing, and unsaved work can be lost.

A program with a window is asked to close first, so it can offer to save. If it's still open after 5 seconds, you can choose "Force close", which you also have to hold. A program without a window is ended straight away.

The question warns you if closing would also stop a terminal, Docker, WSL or a VPN.

<details>
<summary><b>How closing by accident is prevented</b></summary>

- A program has to be opened before a close button appears.
- Cancel sits under the mouse, so a double-click cancels.
- A click, a short press or sliding off the button does nothing.
- Rows don't move while the mouse is over the list.
- The question goes away after 10 seconds.
- Windows reuses PIDs. The app checks that a PID still belongs to the same program before closing it.

</details>

<details>
<summary><b>How the figures are worked out</b></summary>

- CPU is a share of the whole PC, so all programs together reach 100%.
- Memory is what a program holds that no other program shares, as in Task Manager's main list. An opened program also shows committed memory, which is what Windows has promised it.
- GPU is the busiest part of the graphics card. It's blank for a program that isn't using it. The total also counts software-only graphics adapters.
- "Other" is CPU use that belongs to no listed process, such as ones that ended between readings.

</details>

<details>
<summary><b>What counts as a slow moment</b></summary>

- CPU over 90% for 10 seconds
- Committed memory passing 90% of its limit
- A window that stops responding
- The widget itself being held up for more than 3 seconds

The newest 200 are kept. You can read and clear them in Settings.

</details>

## What it costs

On a 16-thread PC under full load, the whole app used about 0.1% of the CPU with the list closed, 0.2 to 0.4% with it open, and 0.02% while hidden. It used about 115 MB of memory on the screen and 15 MB hidden.

## Privacy

The app never connects to the internet itself, and has no accounts or tracking. It saves two files in `%APPDATA%\icpu-and-more`: your settings, and the slow moments. Slow moments hold program names and figures, never command lines.

Its windows are drawn by Microsoft Edge WebView2, which keeps its own working files in `%LOCALAPPDATA%\app.icpuandmore.desktop`. WebView2 is Microsoft's, and may send Microsoft diagnostics of its own.

## Building

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org), and the "Desktop development with C++" part of the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). Then run:

```powershell
powershell -ExecutionPolicy Bypass -File src-tauri/build.ps1
```

The installer goes in `installers`, with its SHA-256. The script keeps the path of your home folder out of the program and stops if it finds your Windows user name in it.

If you change the libraries, run `python src-tauri/make-licenses.py` first. It updates `THIRD-PARTY-LICENSES.txt`, which is installed with the app.

<details>
<summary><b>Running the tests</b></summary>

The Python checks need `pip install -r tests/requirements.txt` and Microsoft Edge.

```powershell
cd src-tauri; cargo test; cargo build; cd ..
python tests/ui_check.py         # the widget's page, with made-up data
python tests/app_check.py        # the real app. It closes only programs it started.
python tests/settings_check.py   # the real settings window
python tests/menu_check.py       # the menu's commands. Run these one at a time.
```

After `build.ps1`, these check the finished program. Quit the widget first.

```powershell
python tests/hide_check.py       # hiding unloads the page
python tests/restart_check.py    # quitting and reopening straight away
```

</details>

<details>
<summary><b>Where things are</b></summary>

| Folder or file | What's in it |
|:--|:--|
| `src-tauri/src/safety.rs` | The only place that decides what can be closed |
| `src-tauri/src/close.rs` | The only place that closes anything |
| `src-tauri/src/sample.rs`, `list.rs` | Reading Windows' figures |
| `src-tauri/src/slow.rs` | What counts as a slow moment |
| `src-tauri/src/view.rs` | Turns the figures into what the widget shows |
| `src-tauri/src/app.rs` | The threads and the app's state |
| `src-tauri/src/windows.rs` | Windows, menu and tray icon |
| `ui/` | The pages, in plain HTML, CSS and JavaScript |
| `docs/make_pictures.py` | Remakes the pictures on this page, and `docs/social.png`, which GitHub can show for shared links |
| `src-tauri/make-icons.py` | Remakes the icons and installer pictures from `src-tauri/icons/emblem.webp` |

</details>

## License

iCPU and More is under the [MIT License](LICENSE). The font is Geist, under the SIL Open Font License in [`ui/fonts/LICENSE`](ui/fonts/LICENSE). The licenses of the libraries inside the app are in [`THIRD-PARTY-LICENSES.txt`](THIRD-PARTY-LICENSES.txt).
