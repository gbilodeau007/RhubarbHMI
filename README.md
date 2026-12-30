# RhubarbHMI

HMI screens for [RhubarbPi Studio](https://github.com/gbilodeau007/rhubarbpi-studio) PLCs, in the
style of TIA Portal Unified. Written in Rust.

A Raspberry Pi with the 7" Touch Display 2 shows the screens as a web page in a browser in kiosk
mode. Other computers open the same page over the network. Values come from the PLC over OPC UA.

**Status:** the editor (RhubarbHMI Studio), the runtime and the kiosk for the Pi are complete. They were
tested with the PI_OPCUA simulator, and the kiosk in a Debian 13 virtual machine with a 720x1280 touch screen. On
real hardware, version 0.1.5 worked in a live test with a Raspberry Pi 5, a PLC and a drive, including the change to the
desktop and back. It was not a long or complete test.

## Try it

```bash
cargo run --release -p hmi-ide -- examples/Simulator_demo.hmiproj
```

Press F5: the screens open in the web browser with made-up values, without a PLC. For scripts and
animations, open [examples/Scripts_and_animations.hmiproj](examples/Scripts_and_animations.hmiproj);
for the gauge, slider, switch, trend and alarms,
[examples/Trend_and_alarms.hmiproj](examples/Trend_and_alarms.hmiproj).

## Raspberry Pi with a touch panel

Needs a Raspberry Pi 2 or newer with Raspberry Pi OS (Bookworm or Trixie, 32 or 64 bit, Lite or with desktop) and an
internet connection for the installation. Copy `rhubarbhmi-<version>-raspberry-pi.run` (see
[Installers](#installers)) to the Pi, then, on the Pi:

```bash
sudo sh rhubarbhmi-0.1.5-raspberry-pi.run
```

It installs the runtime as a service and the kiosk, asks for a PIN, and shows the address for *Download to panel* in
Studio. With a desktop on the Pi, restart it once: **the HMI then takes the place of the desktop**.
Running a newer file updates it; the project and the PIN stay. `--no-kiosk` installs only the runtime, `--uninstall`
removes everything but the project and the PIN, `--purge` those too.

| On the Pi | |
| --- | --- |
| `rhubarbhmi status` | Is it running, and at which address |
| `sudo rhubarbhmi pin` | Set the PIN for Studio and other computers |
| `sudo rhubarbhmi password NAME` | Set the OPC UA password of a connection |
| `sudo rhubarbhmi rotate 270` | Turn the picture and the touch: 0, 90, 180, 270 or `auto` |
| `sudo rhubarbhmi kiosk off` | Bring the desktop back (after a restart); `on` for the HMI |
| `sudo rhubarbhmi log` | What the runtime and the screen reported |
| `sudo rhubarbhmi restart` | Restart the runtime |

`pin` and `password` also restart the runtime: open pages lose their connection for a few seconds.

- The Touch Display 2 is a portrait screen: `auto` turns it by 90 degrees. If the picture is upside down, use
  `rotate 270`; for a project in portrait, `rotate 0`.
- If the browser crashes, or its page freezes for about 30 seconds, it is started again.
- Settings are in `/etc/rhubarbhmi.conf` (port, options of the runtime) and `/etc/rhubarbhmi-kiosk.conf`. The project, PIN,
  passwords and certificates are in `/var/lib/rhubarbhmi`.
- The runtime has its own user without rights: scripts can't read `/home`, use devices such as GPIO, or write outside
  `/var/lib/rhubarbhmi`. Put a virtual environment for `--python` in `/opt`, for example.
- Trends and alarms show the browser's time: set the Pi's time zone. A Pi without a clock battery has the wrong time after
  power-on until it reaches a time server.
- On a Pi that also runs `plc-runtime`, both services run side by side; the PLC's own panel window belongs to the desktop
  and is not shown while the kiosk is on.

### To the desktop and back

A button with the function *Exit to desktop* leaves the HMI for the Pi's desktop (Raspberry Pi OS with desktop). It works
on the panel's own screen only. The runtime goes on: other computers, alarms, trends and scripts are not interrupted.

On the desktop, the window **RhubarbHMI panel** opens by itself and is in the menu. It shows the runtime's name, address,
version, project, PLC connections and messages. Its **START**, pressed twice, shows the HMI on the whole screen again;
**the desktop closes, with every program open on it**.

After power-on the HMI is there again, unless the kiosk was switched off with `rhubarbhmi kiosk off`. Whoever can press the button can use
the desktop: put it on a screen that not everyone reaches.

### Updating the runtime from Studio

*Panel ▸ Update runtime…* sends a `rhubarbhmi-runtime-<version>-….bin` (`pi-64bit`, `pi-32bit` or `pc`) and starts it. It needs
the PIN; the HMI is away for some seconds. The project and the PIN stay.

- It replaces the runtime and its web page. The kiosk, the service and the command `rhubarbhmi` change only with the
  installer, which also takes the place of what Studio sent.
- The new program gets no more rights than the old one. It is in `/var/lib/rhubarbhmi/runtime`. If it doesn't stay up, the
  installed one takes over again after a few tries.
- Version 0.1.4 and older can't be updated this way: run the installer once.
- With `--no-scripts`, updates are off too: whoever sends a program can run anything the runtime's user can.

## RhubarbHMI Studio

- **Screens**: drag objects from the toolbox to the screen, or double-click them. Drag a tag to the
  screen for a lamp or an I/O field, or onto an object to give it that tag. The properties, and a
  button's events, are on the right.
- **HMI tags**: import them from a RhubarbPi project (the tags its `TPO_OPCUA` shows) or from an OPC
  UA server that is running. Renaming a tag, screen or connection updates everything that uses it.
- **Problems** are listed at the bottom; click one to go there. A project with problems can be
  saved and opened, but not previewed or downloaded.
- **Preview** (F5) runs the real runtime on this computer only. *Preview with PLC* uses the real
  values: its buttons then operate the real machine.
- **Download to panel** sends the project to a runtime on the network, which shows it at once and
  keeps it for the next start.
- **Panel ▸ Open project from panel…** opens the project that is stored there, with its comments and scripts. OPC UA
  passwords and the PIN are not in it. Save it to keep it on this computer.

| Keys | |
| --- | --- |
| Shift+click, or drag around objects | Select several; they align to the first |
| Arrows (Shift: 1 pixel) | Move |
| Alt while dragging | Ignore the grid |
| Ctrl+wheel, wheel, middle button | Zoom and move the view |
| Ctrl+C, X, V, D, A, Z, Y, Del | Copy, cut, paste, duplicate, all, undo, redo, delete |

OPC UA passwords typed in Studio are kept until it closes and are never saved in the project. The
password in a RhubarbPi project is not imported.

## Animations

Each object can change with tags (*Animations*, beside its properties):

- **Appearance**: colors and flashing by ranges of values. The first range that fits counts.
- **Visibility**: shown, or hidden, while the value is in a range. A Bool counts as 0 or 1.
- **Move across, move down, rotate**: in proportion to the value.

While a tag has no value, the object is shown faded, as it was drawn.

## Sliders and switches

- A **slider** moves with the finger from where it is; a touch alone changes nothing. The value is written
  when the finger lets go. If the PLC is lost meanwhile, nothing is written.
- A **switch** sets its Bool to the opposite of what it shows.

## Trends

- A trend shows up to 8 curves over 10 seconds to 7 days. Drop a tag on it for one more curve. All use
  one scale.
- The runtime records from its start, also while nobody looks. Short peaks stay visible in long trends. The
  records are in memory only: **they are lost when the runtime restarts or gets a new project.**
- Hold a finger or the mouse on it to read the values at that time. Where the PLC was not connected
  there is a gap.

## Alarms

Set them up on the *Alarms* page: a Bool that is on or off, or a number above or below a limit, with a
deadband and a delay if the value is unsteady. The runtime watches them on every screen.

- An **error** stays in the list until it is gone *and* an operator has acknowledged it. A **warning**
  leaves by itself.
- An *alarm list* shows the alarms of now and a log of the last 200 events. An *alarm indicator* shows
  how many there are, flashes while one is not acknowledged, and opens a screen.
- Acknowledging needs the right to operate. It only tells the HMI, not the PLC.
- Without a connection an alarm stays as it was, and the list says how many are not watched.
- The list is in memory and starts again with the runtime. Every event is also in the runtime's own log output.
- Conditions are checked as often as the connection is read (200 ms by default). Have the PLC hold shorter signals.
- Times come from the computer the runtime runs on. A Pi without network or a clock battery has the wrong
  time after a power cut.

**These alarms inform. They don't replace the safety functions of the machine.**

## Python scripts

Write them on the *Scripts* page. A button's event or a screen that opens starts one with the function
*Run script*. A script can also run by itself: at the start, at a fixed interval, or when tags
change.

```python
step = 10 if event.object == "Faster" else -10
tags["Speed_Setpoint"] = max(0, min(100, tags["Speed_Setpoint"] + step))
```

| In a script | |
| --- | --- |
| `tags["Speed"]`, `tags.get("Speed", 0)` | Reads a tag; without a value the first is an error, the second gives 0 |
| `tags["Speed"] = 50` | Writes it to the PLC |
| `show_screen("Main")`, `message("Done")` | For whoever used the button; without one, on the panel, or for everyone |
| `shared["count"]` | Values kept for the next run and other scripts, until the runtime restarts |
| `event.kind` | `press`, `release`, `click`, `open`, `change`, `timer` or `start` |
| `event.screen`, `event.object`, `event.tag`, `event.value` | Where it comes from |

- They run with the `python3` of the panel, or another one: `--python PATH`, such as that of a virtual
  environment with more packages. Files they open by name are in `files` in the data folder.
- One script runs at a time, for at most 5 seconds; then it is stopped and `shared` is emptied.
  **Use *Set bit* and *Reset bit*, not scripts, for a button that is held to move something**: a script may
  have to wait for others.
- Someone who only watches starts no scripts.
- Values change as often as the connection is read (200 ms by default). Shorter changes are missed.
- **Scripts can do anything the runtime's user can**, and so can everyone with the panel's PIN, by
  downloading a project or an update. Use a long PIN (up to 12 digits), don't run the runtime as root, and use
  `--no-scripts` where scripts are not needed.

## Runtime

```
rhubarbhmi-runtime [--port 8080] [--bind 0.0.0.0] [--data FOLDER]
                                                               run what Studio downloaded
rhubarbhmi-runtime PROJECT.hmiproj                             run this file; takes no downloads
rhubarbhmi-runtime PROJECT.hmiproj --check                     only check the project
rhubarbhmi-runtime --no-scripts                                don't run Python scripts
rhubarbhmi-runtime --set-pin                                   PIN for other computers
rhubarbhmi-runtime --set-password CONNECTION                   OPC UA password
```

This is for running it by hand; on a Pi, the [installer](#raspberry-pi-with-a-touch-panel) sets it up as a service.
Set a PIN first: without one it takes downloads only from its own computer. Then start it without a project and download
one from Studio.

After changing the PIN or a password, restart the runtime.

The PIN, the OPC UA passwords and the certificates are in `~/.local/share/rhubarbhmi` (or
`--data`), never in the project.

If the stored project can't be used, for example after going back to an older version, the runtime says so on the screen
and waits for a download.

### Who may operate

- **The panel itself** (a browser on the same computer, at `localhost`) always.
- **Other computers** can watch and change screens. To operate, to download or open the project, or to
  update the runtime, they need the PIN; without a PIN set they can only watch. A login ends after 15 minutes without operation. After 5 wrong PINs,
  logins pause for 30 seconds, then twice as long each time, up to 10 minutes.
- The page is plain HTTP: someone who can listen on the network can read the PIN and the
  project. Use it on a network you trust. Don't put a reverse proxy on the same computer that passes `localhost` as the
  host: everyone behind it would count as the panel.

### Buttons and lost connections

- Browsers don't write tags. They report the object that was used, and the runtime does what the
  project says.
- `on_release` also runs when the browser closes, freezes or loses the network with the button down,
  and when the runtime is stopped normally.
- If the link to the PLC is lost meanwhile, the release is written when it is back. Presses made while
  it is lost are refused, not written later.
- The runtime can't release anything if it crashes or its computer loses power. **For jogging a
  machine, have the PLC watch the link too**, and never use the HMI as an emergency stop.

## Project format

See [examples/Simulator_demo.hmiproj](examples/Simulator_demo.hmiproj), and
[project.rs](crates/hmi-core/src/project.rs) for every property and its default.

A tag's `node` is its OPC UA NodeId. For a RhubarbPi program with a `TPO_OPCUA`, that is
`ns=2;s=Tags.<name>`.

| Object | Shows or does |
| --- | --- |
| `Line`, `Rectangle`, `Circle`, `Text` | Drawing |
| `Button` | Actions `on_press`, `on_release`, `on_click` |
| `IoField` | A tag's value; with `"mode": "input_output"` a touch keypad to enter one |
| `Lamp` | A Bool, or a number other than 0 |
| `Bar`, `Gauge` | A number, with a scale; the gauge with colored zones |
| `Slider`, `Switch` | Set a number or a Bool |
| `Trend` | Numbers over time |
| `AlarmList`, `AlarmIndicator` | The project's `alarms` |

Actions: `set_bit`, `reset_bit`, `invert_bit`, `set_value`, `run_script`, `change_screen`, `exit_to_desktop`.

This version writes format 4 (2 added scripts and animations; 3 alarms and the objects from `Gauge`
on; 4 `exit_to_desktop`) and reads all of them. Older runtimes refuse it instead of leaving those out: update the runtime on the
panel together with Studio.

A value the PLC doesn't deliver shows as `#####` or `?`, never as an old value.

## Installers

`packaging/build-installers.sh` builds them on a Linux PC into `target/installer/`; `pi`, `linux` or `windows` after it
builds only that part. It needs:

```bash
rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf x86_64-unknown-linux-musl x86_64-pc-windows-gnu
```

```bash
sudo apt install mingw-w64 nsis
```

| File | Installs |
| --- | --- |
| `rhubarbhmi-<version>-raspberry-pi.run` | Runtime and kiosk on a Raspberry Pi, or a PC with Debian |
| `rhubarbhmi-runtime-<version>-….bin` | The runtime alone, for *Update runtime…* in Studio |
| `rhubarbhmi-runtime_…deb`, `rhubarbhmi-kiosk_…deb` | The same as packages |
| `rhubarbhmi-studio-<version>-linux-x86_64.run` | Studio for you only, without root; `--system` with sudo for everyone, `--uninstall` removes it |
| `rhubarbhmi-studio_<version>_amd64.deb` | Studio on Debian 13, Ubuntu 24.04, Mint 22 or newer |
| `rhubarbhmi-studio-<version>-windows-x86_64-setup.exe` | Studio on 64-bit Windows 10 or 11 |
| `rhubarbhmi-studio-<version>-windows-x86_64.zip` | The same without installing |
| `rhubarbhmi-studio-<version>-macos-universal.dmg` | Studio on a Mac (Apple Silicon or Intel, macOS 11 or later); built separately, see below |

The Windows files are not signed, so Windows warns before it starts them.

### Studio on a Mac

Open the disk image and drag **RhubarbHMI Studio** onto **Applications**. The app is not signed with an Apple Developer ID,
so macOS blocks it the first time: open it once, then choose **Open Anyway** in **System Settings › Privacy & Security**.
macOS 15 or later also asks whether it may find devices on your local network; without that it reaches neither the panel
nor the PLC.

Shortcuts use ⌘ in place of Ctrl. The preview is F5 (fn+F5 on most Mac keyboards) or the toolbar's button. Scripts need
Python 3, from python.org or Homebrew for example.

The disk image can only be built on a Mac, with `packaging/build-installer-macos.sh`. Without one, run the **macOS
installer** workflow (`.github/workflows/macos.yml`) from the Actions tab on GitHub: it builds the disk image, installs and
tries it, and keeps it with screenshots as the run's artifact.

## Parts

| | |
| --- | --- |
| `crates/hmi-core` | The project format and its checks |
| `crates/hmi-ide` | RhubarbHMI Studio |
| `crates/hmi-runtime` | OPC UA client, web server, and the page in `web/` |
| `packaging` | Installers, the services and the kiosk (`pi/`), and the icon |

## License

MIT
