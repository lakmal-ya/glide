# Glide

A menu bar, a dock, desktop widgets, a file window and a terminal for Windows 11, in the manner of macOS. Written in Rust,
one file of about 6 MB, about 45 MB of memory. Inspired by [Smooth](https://github.com/fursonek/smooth); the code is its own.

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
glide --early       start at once after sign-in, by a task of Windows (it asks for your Yes)
glide --files       a new file window; a folder may follow
glide --tasks       what is running; with a file or folder: who is using it
glide --tasks --apps  installed programs, to remove them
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
| **Dock** | Apps, pinned programs (Files and Terminal are added once), other open programs, Show Desktop, the downloads, the bin. Icons grow under the pointer and bounce when opened; a dot marks what is running. Click opens, switches or minimises; right click lists windows, shows all, hides, keeps or removes, quits. The bin can be emptied there (Windows asks first); an empty place has the settings of the dock |
| **Liquid glass** | widgets, dock and menu bar are clear, with bright rims, and a round edge that bends the wallpaper behind it. With a window behind the dock, and in the panels, the glass is blurred, so everything can be read. Seven other kinds are in the settings |
| **Themes** | eight looks, each with its own clear glass and accent: Clear, Wallpaper, Dunes, Aurora, Ember, Emerald, Midnight, Sakura, all of them dark and light. *Wallpaper* takes its colours from your own wallpaper and follows it when you change it |
| **Motion** | springs, so everything can change its mind halfway. A minimised window pours into its icon and comes out of it again (genie); panels pop out of the button they belong to; glass gives way and lights up under a finger; the chosen line of a menu blinks; switches slide; icons grow into the dock and shrink out of it. All of it is off when Windows is told to show no animations, and the genie has a switch of its own |
| **Island** | black, in the middle of the menu bar. It shows what plays, with bars that dance; under the pointer it opens and has the buttons. It shows a running timer, the volume, and what other programs tell: click to go to the program. It also does so over a maximised window, where Windows would keep quiet, but not over a film or a game, nor with *Do not disturb* on |
| **Buttons for messages** | a message that names a day or asks for something can be put on the to-do list with one click. Codes and passwords are left alone. More [below](#messages-and-the-small-ai) |
| **Window previews** | hold the pointer on a running program in the dock for half a second: its windows appear above it, small and alive, four at most. Click one to go to it |
| **Downloads** | an icon in the dock beside the bin. While a browser downloads, it shows how much is there; when a file is done it hops and counts. The icon is a pile of the newest ones, or a folder. A click lets them fly out as a fan, as on a Mac; the last one leads to the rest. Click one to open it, a folder to look into it, right click to see it in its folder; arrow keys, Enter and Backspace work too. Right click on the icon chooses pile or folder, fan, grid or list, and the order |
| **Corners** | the top corners of the screen are round, as on a MacBook; a switch in the settings |
| **Window buttons** | red, yellow and green at the left of every window, for close, minimise and maximise; the buttons of Windows are covered. A switch in the settings; for one program, right click it in the dock |
| **Memory and startup** | under the mark, or a click on C and M in the menu bar: why the computer is slow, in a sentence; what uses the memory, with a button to end it, switches for what starts with Windows, sleep for idle programs, and the windows nobody used for half an hour |
| **Remove apps** | under the mark: everything that is installed, how large it is and when it was last opened, which of it nobody needs, and a button to remove it. What Windows and the computer need is locked |
| **Shut down and keep apps** | under the mark: the computer goes off, and when it is on again everything is as you left it, with what runs in the terminals. This is the hibernation of Windows; connections to other computers end. Restart now and then all the same, updates need it |
| **Clean up Windows** | under the mark: switches for suggestions, offers and tips of Windows, all off at once, and back as it was |
| **Full screen** | a maximised window has the whole screen. Hold the pointer at the top edge for the menu bar, at the bottom edge for the dock |
| **Menu bar, left** | the mark (settings, force quit, sleep, restart, shut down with or without keeping the apps, lock), then the program in front and its windows, then its menus: File, Edit, View and so on |
| **Menu bar, right** | music, timer, load, search, state of the machine, clock |
| **Search** | files and folders, apps, settings pages, sums, `timer 10`, `timer 1h30`, the web. Ctrl+Shift+Enter runs an app as administrator and shows a file in its folder, as does the right button. Pages of Glide are found by what they are for: `ads`, `slow`, `reminder` |
| **Control centre** | Wi-Fi, Bluetooth, refresh rate, dark mode, brightness, volume, power mode. The wheel over its icons changes the volume |
| **Players** | in the clock panel, once more than one thing can play: YouTube in a browser, Spotify, VLC, each with its own play and pause |
| **To do** | things to do on any day of the calendar, in the clock panel and as a widget; one with a time ("call mum 17:30") reminds you; kept in a file on your computer |
| **Widgets** | clock, calendar, to do, weather and what to wear for it, battery/processor/memory/disk, music; on the desktop below all windows, painted only while the desktop can be seen |
| **Settings** | under the mark: dock size, magnifying, auto-hide, themes, colours, eight kinds of glass, the island, widgets, terminal profile, start with Windows |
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
| two, tap twice | Smart zoom: the screen twice as large around the pointer, in every program. Move the pointer to see the rest; the same again, or any other gesture in this table that Glide reads, goes back |
| two, turn | turns the picture in Quick Look (the file stays as it is), or a PDF in Edge |

Up, and four fingers left and right, are done by Windows. For the others Glide reads the touchpad itself and switches off
what Windows would do. What the touchpad was set to is written to `touchpad.txt` first and put back when Glide ends, by
the same guard as the taskbar; a setting you change in the meantime stays yours.

Should Glide break, the guard starts it again, unless that happens in its first minute. Ended by you, it stays ended.

One tap with two fingers is a right click. To tell it from two, Glide lets it wait a quarter of a second; one that is pressed down,
one from a mouse and one over a program that runs as administrator do not wait. `smart_zoom = false` in the settings file ends that.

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

## Finding files

`src/index.rs`. Type a part of the name; more words may also be in the names of the folders above, so `invoice march` finds
`March\Invoice.pdf`. The names of all files are read once after the start (120,000 in about a second on the laptop it was
made on) and kept in memory, about 4 MB for that many. After that Windows reports what changes. Nothing is written down or
sent anywhere, no file is opened, and what is written inside files is not searched.

Left out: Windows, installed programs, hidden files, drives on USB, and folders tools fill, such as `node_modules`.
`find_files = false` in the settings file turns it off.

## The file window

A sidebar, a toolbar, search and a path bar around the view of files that Windows gives to any program. Copying,
dragging, right click, renaming and previews are those of Explorer; Glide itself never touches a file.
The sidebar has what is pinned in Explorer. Search finds words in names, below the folder that is shown.

| Keys | |
|---|---|
| Alt+left, right, up | back, forward, the folder around it |
| Ctrl+1, Ctrl+2 | icons, list |
| Ctrl+F, Ctrl+N, Ctrl+W | search, new window, close |
| Space | a look into the selected file without opening it (`src/peek.rs`): text, pictures, and what Windows has a preview picture for. The arrows go on to the next one, Space or Esc closes it |

It has no tabs and no columns. Win+E and other programs still open Explorer.

## Memory

The line at the top (`src/why.rs`) names at most two reasons: memory nearly full, a program that keeps a fifth of the
processor busy for ten seconds, one that moves much data, one that grew steadily for 20 minutes or more, a full disk.

*Clean Up Windows* (`src/calm.rs`) changes only settings of the user in the registry. What was there before is written to
`calm.toml` first. Windows may bring new kinds of offers with an update. Copilot and widgets are apps, to be removed in the
settings of Windows; security updates and the virus protection are left alone.

*Memory and Startup* only shows and ends things. A switch there is the same as the one in Task Manager; off, a program
no longer starts by itself. What was installed for all users is not listed, that needs an administrator.
There is no button to free all memory at once: that also hits what is in use, which then has to come back.

*Let them sleep* (`src/nap.rs`) follows the App Nap of macOS. Every 30 seconds Glide looks at how much each process has
worked. One that did nothing for 5 minutes (15 for the program in front) gives its memory back: Windows packs it or drops
what is on the disk anyway. The process keeps running, and what it needs comes back when it touches it, so the first
moment in a window that slept can be slower. In a test with a separate VS Code, 862 MB became 188 MB, and Windows had
about 630 MB more free after paying for the packed part.


## Activity Monitor

**Ctrl+Shift+Esc**, *Activity Monitor…* under the mark, or the search. It is a program of its own that starts before all
others, so it opens also when the computer is busy or the rest of Glide does not answer. Without Glide, or in front of a
window that runs as administrator, the same keys open the Task Manager of Windows as before: nothing in the registry is changed.

| | |
|---|---|
| **Processes** | programs with their processes, processor, memory, data; what does not respond is marked. Type to search, click a column to sort, right click for more. *Quit* asks a program to close, *Force Quit* ends it; what Windows needs to run cannot be ended |
| **History** | the last hour, day, week or 30 days. Click the graph to see who was busy at that moment |
| **Files in Use** | drop a file or folder on the window to see which programs are using it, for when it cannot be deleted |
| **Apps** | what is installed, by name, size or how long nobody opened it, with a *Remove…* button |

*Apps* (`src/remove.rs`) removes nothing by itself: one program at a time, after a question. Programs from the Microsoft
Store go at once. For the others their own uninstaller is started, and Windows asks for the permission: Glide never runs
with the rights of an administrator. *Safe to remove* is a fixed list of programs that come with Windows and that nothing
else needs; about everything else Glide says so only if it knows. Drivers, parts of Windows, OneDrive and Linux are locked.
What was removed is written to `%LOCALAPPDATA%\Glide\removed.toml`; four times a day Glide looks whether an update brought
it back and says so once. "Opened" is what Windows wrote down, and it does not notice every start.

The history (`src/past.rs`) is written once a minute: the few programs that worked the most, had the most memory or moved
the most data. About 200 KB a day in `%LOCALAPPDATA%\Glide\history`, only names of programs and numbers, older days are
deleted, and nothing leaves the computer. A switch in the settings turns it off.

On the laptop it was made on, a click is handled in 1 to 4 ms, also with all 12 threads of the processor busy; the window
opens in about 0.2 seconds then, and takes 40 MB. Files used by a program of another user are found only by asking Windows
file by file, so in a very large folder not all of those are seen. Temperatures and the graphics card are not shown.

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

Docker cannot run in it, so the command `docker` there hands the work to Ubuntu, which starts when it is needed, stays
while a container runs, and ends by itself afterwards. That works for folders on a Windows drive. WSL 1 also does not
start `node` and `php` as they come; `glide-fit` repairs such programs after every change by apt, or by hand:
`sudo glide-fit file`. Systemd is off. It has a home folder of its own; keys and passwords are not copied. Glide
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

After a restart of the computer the windows come back: where they were, with their tabs, their last 2000 lines and
their folders. What ran in them is not started again. For that the text is written to `%LOCALAPPDATA%\Glide\terminals`
within a minute and at shutdown, on this computer only; it can hold whatever a program showed. Closing a window deletes
it, the switch *Reopen windows after a restart* deletes all of it. The folder is known if the shell tells it; in `~/.zshrc`:

```zsh
_folder() { print -rn -- $'\e]7;file://localhost'"${PWD//\%/%25}"$'\a' }
autoload -Uz add-zsh-hook && add-zsh-hook precmd _folder
```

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
| `again.rs` | terminals that come back after a restart |
| `hint.rs`, `brain.rs` | what a message asks for; the small AI |
| `chat.rs`, `hear.rs`, `voice.rs` | the talk with an AI; speaking to it; reading aloud |
| `touch.rs` | the touchpad: its reports, what they mean, the settings of Windows |
| `weather.rs`, `live.rs` | the weather and what to wear for it; the live wallpaper |
| `zoom.rs` | smart zoom, with the magnifier of Windows |
| `slides.rs` | the windows as pages, moved by three fingers |
| `expose.rs` | the windows of one program side by side |
| `lights.rs` | the round buttons on other windows |
| `files.rs` | the file window |
| `tasks.rs`, `procs.rs` | the Activity Monitor; programs, their processes, ending them |
| `remove.rs` | installed programs: what they are for, which can go, removing them, noticing when they come back |
| `past.rs` | what was busy, for 30 days |
| `locks.rs` | who is using a file |
| `memory.rs` | what uses memory, what starts with Windows |
| `keys.rs` | the Windows key |
| `taskbar.rs` | hiding, restoring, the guard |
| `todo.rs` | things to do and their reminders |
| `index.rs` | the names of all files |
| `stack.rs` | the downloads in the dock |
| `lens.rs` | how the edge of the clear glass bends the wallpaper |
| `genie.rs` | the picture of a window, cut into strips that flow into the dock |
| `notify.rs` | what other programs tell through Windows |
| `rules.rs` | decisions without any Windows in them, tested in every combination |
| `shots.rs` | the test that compares every panel with a saved picture |
| `calm.rs`, `why.rs` | the switches of Clean Up Windows; why the computer is slow |
| `sys.rs`, `audio.rs`, `media.rs`, `net.rs`, `apps.rs` | battery and screen, sound, music, network, programs |

For tests, only with `--try`, `--files`, `--tasks` and `--terminal`: `GLIDE_HOME` moves the data folder; `GLIDE_SHOW=home|start|quick|system|settings|memory|menu|widgets` opens a panel at the start, for screenshots. The real Glide ignores them.

`tools\check.ps1` runs all tests, compares a picture of every panel with the saved one and starts the program once; `tools\install.ps1`
does the same and installs it only if everything is right (`-Back` returns to the version before).

## Messages and the small AI

When a message in the island asks for something, it gets buttons: *Remind me* (with the day and the time it names), *Reply*
(opens the program). Nothing happens until you click. Advertising gets no buttons.

**Codes, passwords and bank details are left alone.** A message that looks like one (a sign-in code, an OTP, a PIN, a card
number, a balance) is not shown in the island, gets no buttons and never reaches the AI. The banner of Windows shows it as always.
Words and numbers are how it is recognised, in English, so one in another language can be missed.

The day, the time and the kind of message are found by plain rules in `src/hint.rs`, not by an AI: they are exact, need no
memory, and know English only. They see only what the notification shows, not the whole message.

*Small AI* in the settings adds a short name for the reminder: "Can you send me the slides for the workshop tomorrow
at 3pm?" becomes "Send workshop slides to Mia". It is off until you turn it on. Then:

- Glide downloads two files once, 724 MB together, and uses them only if their checksums are the expected ones: the model
  [LFM2.5 1.2B](https://huggingface.co/LiquidAI/LFM2.5-1.2B-Instruct-GGUF) by Liquid AI and the server of
  [llama.cpp](https://github.com/ggml-org/llama.cpp). Turning the switch off deletes them.
- It runs on the processor, no graphics card needed. It uses about 750 MB while it is loaded and closes after 30 seconds
  without work. With little free memory, or with the battery saver on, it does not start.
- **Your messages stay on the computer.** The AI answers only to this computer and only to Glide, and is started in offline mode.
  Glide saves no message and no answer; only what you put on the
  list is kept.
- It can choose a bad name. Look at it before you click.

In the search, `remind me at 17:30 to call mum` puts it on the list as well, without the AI.

## Asking an AI, speaking to it, and reading aloud

Type a question into the search, or choose *Ask the AI…* under the mark. There are two, and you choose:

- **Small AI**: the same as above, on this computer, offline. It answers in a second or two. It is good for a sentence to
  rewrite or an idea, and often wrong about facts.
- **Claude, online**: needs [Claude Code](https://claude.com/claude-code), signed in, and uses its account and limits. What you type is sent to
  Anthropic. It can search the web; it sees no files, no messages and nothing else of the computer. `claude_model` in the
  settings file says which one answers (`sonnet` at first).

Enter never sends a question to Claude by itself, you have to choose that line. Changing from one to the other begins a new
talk, so nothing typed for the small one is sent. Glide keeps a talk in memory only, until *New* or until it ends. Neither of them can
do anything on the computer. A click on an answer copies it; the wheel or the arrows scroll.

In the search, the chat and the to-do field, Ctrl+V pastes, Ctrl+C copies, Ctrl+X cuts and Ctrl+A selects everything.

**Speaking instead of typing.** Click the microphone in the chat, or type `talk` into the search, and speak English. It is sent when you
stop speaking; a click on the microphone or Enter ends it at once. The first time, Glide asks and then downloads 199 MB once:
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) and a speech model, used only if their checksums are the expected ones. It runs
on the processor, offline. The microphone is open only while the button is lit, the sound is never written to the disk, and the program
that understands it has no part for a network. What was understood goes to the AI you chose, so to Claude only the words, never the sound.
It needs the Microsoft Visual C++ runtime, which most computers have.

*Read notifications and to-dos aloud* in the settings uses the voice of Windows, which is offline. It says who a message is from, never
what it says ("You have a message from Mia, in WhatsApp"), and what on the to-do list is due. Answers of an AI are not read. It is off at
first, and silent while *Do not disturb* is on or the screen is locked. *Mute voice* in the chat, or `mute` in the search, silences it at once.

## Weather, and a live wallpaper

Click the weather on the desktop, or type `weather` into the search, and type your town once. Glide shows how it is, the next hours and days,
and **what to wear and take along**: an umbrella and from when, a raincoat if it is too windy for one, boots for snow, a warm coat and gloves, light
clothes and water, sunscreen, lights in fog. Within an hour before rain or snow the island says so once. These are plain rules in `src/weather.rs`, no AI.

The weather comes from [Open-Meteo](https://open-meteo.com/) ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), free for non-commercial use), every half an hour. What is sent there:
the name you type, and then the middle of the town you chose, without an account or a key. Before you choose a town nothing is sent, and Glide does not ask Windows where you are.

The **live wallpaper** moves over your own wallpaper: rain, snow, sun, stars, clouds, fog or a storm, as the weather of your town is now, or one that
you choose at the bottom of the same panel. The mouse goes through it. It rests on battery, while a window fills the screen, while the screen is locked and when animations
are off in Windows. On our laptop it took about 1% of one processor core, and of the graphics in the processor from almost nothing (stars) to about 20% (rain).

## Limits

- Main screen only.
- No three-finger drag: it and the three-finger swipes exclude each other. No dictionary on three fingers.
- How Explorer is told of new touchpad settings is not documented (found by the [WinRust](https://github.com/HuhDept/WinRust) project, Apache-2.0). If a Windows update changes it, Glide says so and the settings count from the next sign-in.
- Windows has no way to ask a program for its menus. Glide reads the real ones of older programs. For VS Code and its relatives, Firefox, Chrome, Edge, Explorer, Files and the terminal it has its own lists, which press the standard shortcuts: changed shortcuts are not known, and commands without one are missing. Everything else gets File, Edit and Window.
- Notification-area icons are not shown. The *Windows taskbar* tile brings the real one back while you need them.
- No Alt+Tab, clipboard list, window previews or notifications; Windows keeps those jobs.
- No names for screen readers yet.
- While a program running as administrator is in front, Windows keeps the keys from Glide.

## Code signing policy

Releases are not signed yet. We are applying for free code signing provided by [SignPath.io](https://about.signpath.io/),
certificate by [SignPath Foundation](https://signpath.org/). Only the setup that GitHub Actions makes from this source is signed, and each
release is approved by hand by [lakmal-ya](https://github.com/lakmal-ya).

**Privacy.** This program will not transfer any information to other networked systems unless specifically requested by the user or the
person installing or operating it. What it shows is read on the computer and stays there. Online are only: a web search you start, the
downloads of the small AI and of the speech program when you turn them on, what you send to Claude, and the weather of the town you chose.

## Licence

[MIT](LICENSE). The program contains the crates named in `Cargo.toml` (MIT or Apache-2.0) and the country list described
under Network Monitor (CC BY 4.0). The small AI and the speech program are not part of it and are downloaded only if you want them: whisper.cpp with its model and llama.cpp are MIT, the
model has the [LFM Open License](https://huggingface.co/LiquidAI/LFM2.5-1.2B-Instruct-GGUF/blob/main/LICENSE), free for companies with less than 10 million US dollars of yearly revenue. Glide has nothing to do with Apple, Microsoft or Anthropic; macOS, Windows and Claude are
their trademarks.
