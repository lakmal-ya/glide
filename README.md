# Glide

A menu bar, a dock, desktop widgets, a file window and a terminal for Windows 11, in the manner of macOS. Written in Rust,
one file of about 6 MB, about 35 MB of memory. Inspired by [Smooth](https://github.com/fursonek/smooth); the code is its own.

![The dock grows under the pointer, the panel behind the clock opens, then the network monitor with its map, devices and alerts](docs/glide.gif)

| | |
|---|---|
| ![The terminal with zsh](docs/terminal.png) | ![The file window](docs/files.png) |
| ![Network monitor: which program used how much](docs/network.png) | ![The countries your computer talks to](docs/map.png) |
| ![All apps, with search](docs/apps.png) | ![Settings](docs/settings.png) |

Names, traffic and costs in the pictures are invented. [The whole desktop](docs/desktop.png) in full size.

## Install

1. Download `Glide-Setup.exe` from the [latest release](https://github.com/lakmal-ya/glide/releases/latest).
2. Open it. The file is not signed, so Windows may warn: *More info*, then *Run anyway*. Each release has a SHA-256 sum.
   See the [code signing policy](SIGNING.md).
3. It installs for you only, without an administrator, and starts with Windows.

To remove it: Windows settings, *Installed apps*, Glide. The taskbar comes back.

**An early version.** So far it was used on one laptop with one screen (Windows 11 Pro, 1920 x 1080). It hides the Windows
taskbar while it runs; if that should ever stay away, `glide --restore` brings it back. Reports from other computers are
welcome under [Issues](https://github.com/lakmal-ya/glide/issues).

## Commands

The installed program is `%LOCALAPPDATA%\Programs\Glide\glide.exe`.

```
glide --try         beside the Windows taskbar; takes no keys. The menu bar still gets its strip at the top
glide               replaces the taskbar
glide --terminal    a new terminal window
glide --files       a new file window; a folder may follow
glide --quit        ends it
glide --restore     brings the Windows taskbar back, whatever happened
glide --install     copies it to your programs and starts it with Windows
glide --uninstall   undoes that
```

## Build

With [Rust](https://rustup.rs) on Windows 11: `.\build.ps1` runs the tests and makes `dist\Glide-Setup.exe`. It is the same
file as `glide.exe`; by its name it knows that it is the setup (`src/setup.rs`). GitHub builds each change, and a tag such as
`v0.1.0` makes a release.

The pictures above: `tools\pictures.ps1` takes them with invented data (`src/demo.rs`), `tools/film.py` makes the film.

## What it does

| | |
|---|---|
| **Dock** | Apps, pinned programs (Files and Terminal are added once), other open programs, Show Desktop, the bin. Icons grow under the pointer and bounce when opened; a dot marks what is running. Click opens, switches or minimises; right click lists windows, shows all, hides, keeps or removes, quits. The bin can be emptied there (Windows asks first); an empty place has the settings of the dock |
| **Corners** | the top corners of the screen are round, as on a MacBook; a switch in the settings |
| **Window buttons** | red, yellow and green at the left of every window, for close, minimise and maximise; the buttons of Windows are covered. A switch in the settings; for one program, right click it in the dock |
| **Memory and startup** | under the mark, or a click on C and M in the menu bar: what uses the memory, with a button to end it, switches for what starts with Windows, sleep for idle programs, and the windows nobody used for half an hour |
| **Full screen** | a maximised window has the whole screen. Hold the pointer at the top edge for the menu bar, at the bottom edge for the dock |
| **Menu bar, left** | the mark (settings, force quit, sleep, restart, shut down, lock), then the program in front and its windows, then its menus: File, Edit, View and so on |
| **Menu bar, right** | music, timer, load, search, state of the machine, clock |
| **Search** | apps, settings pages, sums, `timer 10`, `timer 1h30`, the web. Ctrl+Shift+Enter runs as administrator |
| **Control centre** | Wi-Fi, Bluetooth, refresh rate, dark mode, brightness, volume, power mode. The wheel over its icons changes the volume |
| **Widgets** | clock, calendar, battery/processor/memory/disk, music; on the desktop below all windows, painted only while the desktop can be seen |
| **Settings** | under the mark: dock size, magnifying, auto-hide, colours, widgets, terminal profile, start with Windows |
| **Clock** | player, timer, battery health and power draw, calendar |

Right click on the refresh rate tile makes it follow the charger: 60 Hz on battery, the fastest rate when plugged in.

| Keys (not with `--try`) | |
|---|---|
| Win, Win+S | search and apps |
| Win+A | control centre |
| Win+N | clock panel |
| Win+D | shows the desktop; again brings the windows back |
| volume keys | shown below the menu bar |

## Trackpad gestures

For precision touchpads; not with `--try`. The switch is in the settings under *General*.

| Fingers | |
|---|---|
| three or four, up | All windows: the Task view of Windows, down closes it |
| three, left or right | the next open window; it follows the fingers. Every window keeps its place in the row, minimised ones are left out |
| four, left or right | the next desktop |
| three or four, down | App windows: the windows of the program in front. Click, or arrows and Enter |
| thumb and three, together | Apps |
| thumb and three, apart | shows the desktop; together brings the windows back |
| two, in from the right edge | the clock panel |
| three, tap | search |
| four, tap | the clock panel |

Up, and four fingers left and right, are done by Windows. For the others Glide reads the touchpad itself and switches off
what Windows would do. What the touchpad was set to is written to `touchpad.txt` first and put back when Glide ends, by
the same guard as the taskbar; a setting you change in the meantime stays yours.
Windows itself has tapping to click, two fingers for the right button, scrolling and pinching to zoom.

## The window buttons

Nothing is put into other programs: two small windows lie on each title bar and follow it. The empty part on the right
drags the window, a double click maximises it.

- Programs that run as administrator keep their buttons; Windows does not let others touch them.
- A program with things of its own in the top left corner has little room: the buttons are smaller there and cover its
  icon. If they cover something you need, right click the program in the dock: *Use Windows Buttons*.
- In VS Code `"window.menuBarVisibility": "compact"` makes room; the menu is then behind ≡.
- The preview of window layouts over the maximise button is gone with the button. Win+Z still opens it.

## The menus in the menu bar

`src/menus.rs`. With one menu open, moving along the bar opens the others. A line with an arrow opens its own menu in
the same place. Keys are pressed only once the program has the keyboard back, and only combinations, so nothing is typed
into a text by mistake.

## The file window

A sidebar, a toolbar, search and a path bar around the view of files that Windows gives to any program. Copying,
dragging, right click, renaming and previews are those of Explorer; Glide itself never touches a file.
The sidebar has what is pinned in Explorer. Search finds words in names, below the folder that is shown.

| Keys | |
|---|---|
| Alt+left, right, up | back, forward, the folder around it |
| Ctrl+1, Ctrl+2 | icons, list |
| Ctrl+F, Ctrl+N, Ctrl+W | search, new window, close |

It has no tabs and no columns. Win+E and other programs still open Explorer.

## Memory

*Memory and Startup* only shows and ends things. A switch there is the same as the one in Task Manager; off, a program
no longer starts by itself. What was installed for all users is not listed, that needs an administrator.
There is no button to free all memory at once: that also hits what is in use, which then has to come back.

*Let them sleep* (`src/nap.rs`) follows the App Nap of macOS. Every 30 seconds Glide looks at how much each process has
worked. One that did nothing for 5 minutes (15 for the program in front) gives its memory back: Windows packs it or drops
what is on the disk anyway. The process keeps running, and what it needs comes back when it touches it, so the first
moment in a window that slept can be slower. In a test with a separate VS Code, 862 MB became 188 MB, and Windows had
about 630 MB more free after paying for the packed part.


## AI tokens

A widget on the desktop and a panel (*AI Tokens…* under the mark). `src/ai.rs` reads the token counts that Claude Code
keeps in `~/.claude/projects` and what is left of the plan from `~/.claude.json`; nothing is sent anywhere. Costs are what
the same tokens would cost at API prices of 28 December 2026 (`price()`), not what a plan costs. Limits are as old as the
last time Claude Code asked for them; then it says *up to*, or *not known* once the period is over.

## Network Monitor

The small graph in the menu bar opens it (or *Network Monitor…* under the mark).

- **Traffic**: live, or the last day, week and 30 days. A click on a column shows which programs moved how much then.
  Windows records this itself, so nothing runs for it and it reaches back to before Glide was installed.
- **Map**: the countries of the open connections. The list is inside the program (`assets/geo.bin`, made by
  `tools/geo.py`), so no address is sent to anybody. It says where an address is registered.
- **Devices**: *Who is here?* asks every address of the own network. After that new ones are told.
- **Alerts**: a program online for the first time, a new device, a known Wi-Fi with another router or suddenly without
  its password, somebody on remote desktop. Kept in `network.json`.
- **Block** makes two rules, in and out, in the firewall of Windows, named `Glide: …`; Windows asks for an administrator.
  They stay when Glide is closed, also *Block everything*. `--uninstall` takes them away.

It does not ask *before* a new program connects: that needs a driver or a service with all rights. There are no firewall
profiles and no other computers to watch.

Addresses to countries: [ip-location-db](https://github.com/sapics/ip-location-db), geo-whois-asn-country, CC BY 4.0 by
the [NRO](https://www.nro.net/). Land and countries: [Natural Earth](https://www.naturalearthdata.com/), public domain.

## Docker

`linux/gdocker` goes to `~/.local/bin` in Linux. `gdocker build …` and `gdocker compose build` work like `docker`, but keep a
copy of the project on the Linux disk: Windows reads its own files and sends what changed (`src/pack.rs`). A project with
1,192 files took 32 s to reach Docker with the old builder, 5 to 13 s with BuildKit, 1.2 s this way and 0.6 s after that. The copy goes one way, from
Windows to Linux; other commands go straight to `docker`. Needs `docker-buildx`; `compose build` also needs `docker-compose-v2`
and has not been tried yet.

## Light Linux

`linux\light.ps1` copies the Linux of WSL to `GlideLight`, which runs as WSL 1: no virtual machine, so no memory set aside
for one. Then the settings have the switch *Light Linux* under Terminal. Measured on one laptop, 28 December 2026:

| | Ubuntu (WSL 2) | GlideLight (WSL 1) |
|---|---|---|
| Memory | about 1.3 to 2.2 GB for the virtual machine | about 2 to 3 MB for each shell |
| `git status` on the Windows disk, second time | 227 ms | 34 ms |
| List all files of a project on the Windows disk | 401 ms | 31 ms |
| Start 200 small programs | 89 ms | 1043 ms |
| 1000 small files on its own disk | 11 ms | 248 ms |

Docker does not run in it, and systemd is off. It has a home folder of its own; keys and passwords are not copied. Glide
writes the name servers of the present network to `%LOCALAPPDATA%\Glide\resolv.conf`, which it reads.
`wsl --unregister GlideLight` removes it with everything in it.

## The terminal

A window like Terminal on a Mac: tabs, profiles, 10,000 lines of history. It starts the default Linux of WSL, or
PowerShell if there is none; `terminal_shell` in the settings file changes that. Every window is a process of its own.
The terminal protocol is handled by [alacritty_terminal](https://crates.io/crates/alacritty_terminal) (Apache-2.0).

| Keys | |
|---|---|
| Alt or Ctrl+Shift with T, W, N | new tab, close tab, new window |
| Ctrl+C, Ctrl+V | copy if something is selected (otherwise interrupt), paste |
| Alt+1…9, Ctrl+Tab | another tab |
| Alt+K | clear |
| Ctrl with +, −, 0 or the wheel | size of the letters |
| Shift+PageUp, PageDown | history |
| Ctrl+click | open an address |

One terminal is always started ahead and waits unseen, so a new window opens at once; that also keeps Linux awake.
*Keep one ready* in the settings turns it off and saves the memory.

Right click copies the selection, or pastes. Double click takes a word, triple click a line.

Everything that has no switch is in `%LOCALAPPDATA%\Glide\config.toml`. Quit Glide before editing: it writes the file when it ends.

## The taskbar always comes back

What it was like is written to `taskbar.txt` before it is hidden. A second, tiny process waits for the first one to
end, for whatever reason, and puts the taskbar back. If both die, the next start or `glide --restore` does it.
Nothing is injected, no system file is touched, no administrator rights are needed.

## How it is built

| | |
|---|---|
| `spring.rs`, `query.rs`, `config.rs` | motion, search, sums, dates, settings; no Windows in them |
| `gfx.rs` | glass in the system compositor, content painted by Direct2D on the processor, so the NVIDIA card can sleep |
| `dock.rs` | where the icons stand while they grow |
| `views.rs` | what the bar, the dock and the panels look like, and what can be clicked |
| `app.rs` | state, windows, the loop: follows the compositor while something moves, sleeps otherwise |
| `widgets.rs` | the widgets on the desktop |
| `term.rs` | the terminal |
| `touch.rs` | the touchpad: its reports, what they mean, the settings of Windows |
| `slides.rs` | the windows as pages, moved by three fingers |
| `expose.rs` | the windows of one program side by side |
| `lights.rs` | the round buttons on other windows |
| `files.rs` | the file window |
| `memory.rs` | what uses memory, what starts with Windows |
| `keys.rs` | the Windows key |
| `taskbar.rs` | hiding, restoring, the guard |
| `sys.rs`, `audio.rs`, `media.rs`, `net.rs`, `apps.rs` | battery and screen, sound, music, network, programs |

`GLIDE_HOME` moves the data folder; `GLIDE_SHOW=home|start|quick|system|settings|memory|menu|widgets` opens a panel at the start, for screenshots.

## Limits

- Main screen only.
- No three-finger drag: it and the three-finger swipes exclude each other. No dictionary on three fingers; no rotating.
- How Explorer is told of new touchpad settings is not documented (found by the [WinRust](https://github.com/HuhDept/WinRust) project, Apache-2.0). If a Windows update changes it, Glide says so and the settings count from the next sign-in.
- Windows has no way to ask a program for its menus. Glide reads the real ones of older programs. For VS Code and its relatives, Firefox, Chrome, Edge, Explorer, Files and the terminal it has its own lists, which press the standard shortcuts: changed shortcuts are not known, and commands without one are missing. Everything else gets File, Edit and Window.
- Notification-area icons are not shown. The *Windows taskbar* tile brings the real one back while you need them.
- No Alt+Tab, clipboard list, window previews, notifications or weather; Windows keeps those jobs.
- No names for screen readers yet.
- While a program running as administrator is in front, Windows keeps the keys from Glide.

## Code signing policy

Releases are not signed yet. We are applying for free code signing provided by [SignPath.io](https://about.signpath.io/),
certificate by [SignPath Foundation](https://signpath.org/). Who may sign, what is signed and the privacy policy: [SIGNING.md](SIGNING.md).

## Licence

[MIT](LICENSE). The program contains the crates named in `Cargo.toml` (MIT or Apache-2.0) and the country list described
under Network Monitor (CC BY 4.0). Glide has nothing to do with Apple, Microsoft or Anthropic; macOS, Windows and Claude are
their trademarks.
