# EspressoTang

EspressoOS, a Unix-like operating system in `no_std` Rust, for the Sipeed Tang
Console 138K.

**Status: the board starts by itself, the core from its flash and the kernel from
the SD card. `sh` and some forty small programs run on the AE350, with the
console on HDMI and over USB. The card's FAT32 volume is at `/sd`, and `/root` and
`/etc` are kept on it. Bluetooth keyboards, mice and gamepads work, and so does
Wi-Fi, one or the other from each power-up.**

## The design

EspressoOS is the only operating system on the board. It replaces TinyDesk and
TinyDesk Shell rather than running beside them.

- **AE350 and FPGA fabric** own the machine. The kernel and its programs run on
  the AE350, the RISC-V core inside the GW5AST-138, from the board's DDR3. HDMI,
  sound and the SD card are the fabric's. The DDR3 controller and the
  framebuffer start from [TinyVCMI](https://github.com/aquasock/TinyVCMI)'s.
- **The USB-A port is an I2C bus**, as in
  [TinyTang](https://github.com/aquasock/TinyTang): a Wii Classic controller and
  a DS3231 clock. There is no USB host in the FPGA and no wired USB devices.
- **The BL616 is a peripheral**, the board's radio. Its firmware, `bl616/`,
  leaves the SD card to the FPGA but while it loads another core from it, passes
  the console to a PC, brings Bluetooth keyboards, mice and gamepads, answers
  EspressoOS as `/dev/bl616` and replaces itself over USB. For Wi-Fi it is a
  modem: it joins the network and passes Ethernet frames on. TCP/IP is
  EspressoOS's, and nothing on the BL616 listens.

Another core, such as TinyNES, replaces the whole FPGA and so ends EspressoOS
until its own core is loaded again. `core FILE` does that, below.

The kernel source is
[EspressoWatch](https://github.com/aquasock/EspressoWatch), a port of
[EspressoOS](https://github.com/JorgeGBeltre/EspressoOS) to the ESP32-S3.

## First milestone

`sh` runs on the AE350 from DDR3, over a USB serial console.

1. The one-wire path is proved with TinyVCMI's core and one of its programs.
2. A minimal Rust kernel boots, prints and reports a fault cleanly.
3. The machine timer switches between two tasks that never yield.
4. `sh` runs with pipes, `/dev`, `/proc` and a RAM filesystem.

It is done, and so are an SD card controller in the FPGA and the card's FAT32
volume, with files and settings on it, starting without a PC, and the console on
HDMI, and the BL616's firmware with Bluetooth and Wi-Fi. Next: SSH, so that the board
can be used over Wi-Fi without a PC on its OTG port; then the I2C controller and clock.

## Building and running

`make` builds `userland/` and then the kernel, which carries the programs and
unpacks them into `/bin`. It needs Rust's stable toolchain and Python 3.

`fpga/core/build.sh build/core/a1 1 2 3 4 5 6 7 8 9 10 11 12` builds the FPGA
core, one placement for each seed, in about an hour. It needs TinyVCMI and
Tang-Build beside this repository. Use a seed reported as PASS; it may take more than twelve, or
`REUSE_FROM` and `REUSE_ARGS` on a seed that failed only by a few short video paths (record FPG-001).

The board runs from either USB-C port. The power port's data lines go to the
FPGA; the OTG port's go to the BL616. What the BL616 runs depends on the power
(records BRD-004 and BRD-005):

| Plugged in | The BL616 is |
|---|---|
| the wall, on either port | this project's firmware |
| the wall on the power port, then a PC on the OTG port | this project's firmware, with the console on USB |
| only a PC, on the OTG port | Sipeed's USB debugger: console and core loading, no radio |

It must hold no firmware that takes the SD card, as TinyTang and TangCore do.

`tools/load_core.sh <core.fs>` loads it into a board in one-wire mode until its
power is cut. `tools/flash_core.py write <core.fs>` puts it in the flash the FPGA
loads itself from at power-up, and checks it, in about five minutes. Save what is
there first with `tools/flash_core.py save <file>`; `restore` puts it back.

The core tests the DDR3 and starts the processor by itself. Its boot ROM gives the
PC two seconds and then starts `kernel.bin` from the root of the SD card, or
`kernel.old` if that is missing or damaged. `make install` runs the kernel just
built and has it write itself there, keeping the last one as `kernel.old`; or copy
`build/kernel.bin` to the card on a PC. After a kernel has run, a crash included,
the ROM waits for the PC. `tools/load_core.sh --hold` makes it wait from the start.

`restart` on the board starts the card's kernel again, as a power-up does. `restart FILE`
tries another one, once: if it crashes, the card's kernel is started again, and if it
hangs, a power cycle does that. A damaged file is refused. Only root can.

In Wi-Fi mode and with the SSH key below, `make install BOARD=ADDRESS` needs no USB cable.
It sends the kernel to the card as `kernel.new`, tries it, and makes it `kernel.bin` only
when the board is back on the network running it. That takes about half a minute. The file
goes over the network as it is, not encrypted, and its hash is checked over SSH. The PC's
firewall must let the board connect to it. The core and the BL616's firmware still need
the cable.

`make run` loads the kernel from the PC, whatever is running, and stays as the
console. `make console` joins a kernel that is already running. Ctrl-] leaves;
Ctrl-\ three times sends the board back to its boot ROM.

`make` in `bl616/` builds the BL616's firmware, with Bouffalo's SDK and Tang-Build
beside this repository. `tools/bl616.py update` puts it on the board over USB, with
the board on the wall and the PC on the OTG port; the board must then lose all
power once. `tools/bl616.py check` says whether the image installed is the one
built, and `status` what is running. Only the first install, or one after a power
cut in the update's last 15 seconds, needs the BOOT button inside the case:
`tools/bl616.py install`. Never use the SDK's `make flash`; it overwrites Sipeed's
loader. The kernel and this firmware speak in messages with checksums over the
console's UART (`bl616/src/frame.h`), and in plain text until the kernel asks.

`bt` lists the Bluetooth devices, and `bt help` its commands. `bt keyboard pair`,
`bt mouse pair`, `bt combo pair` (a keyboard and touchpad in one) and
`bt gamepad pair` each take a device that is in pairing mode; it then reconnects by
itself. Two LE devices (keyboard, mouse, combo) and two gamepads (Bluetooth Classic)
can be connected. Used so far: Logitech M750, Rii K06, and an 8BitDo pad in Switch
mode. The keyboard types into the console, with a US layout. `/dev/mouse` and
`/dev/gamepad` give the mouse and the pads to programs, and `inputs` shows them
live. A Wii Classic Controller on the USB-A port is the third gamepad there, and works in
Wi-Fi mode too. The pairings are in the BL616's own flash, which updates leave alone.

Bluetooth and Wi-Fi share one antenna and were not reliable together (records BRD-008
and BRD-010), so only one of them runs, from one power-up to the next. It is Bluetooth
until told otherwise. To change to Wi-Fi, `wifi join NAME` asks for a password and keeps
both, `wifi on` chooses Wi-Fi, and a power cycle does it; `wifi off` and a power cycle
bring Bluetooth back. Wi-Fi mode has no keyboard: use the console on USB. If the network
cannot be joined in the first minute, the next power-up is Bluetooth's again, and `wifi`
then says why. In Wi-Fi mode the board joins its network by itself, `wifi scan` lists
those in range, and `wifi join` joins another at once. `wifi` shows how it is, and `wifi
forget` removes the network. `wifi country CC` says whose radio rules to keep to; it is
US unless set. The BL616 has 2.4 GHz only. The network's password is in the BL616's
flash as it is, not encrypted: whoever has the board can read it. A network that was
joined with a password is not used if it no longer asks for one.

`ping HOST` tests the way to another machine, by name or address, and `nc HOST PORT`
opens a TCP connection. Programs have EspressoWatch's sockets, for TCP, UDP and ICMP
over IPv4, and can connect and listen; `echod PORT` sends back what it gets, for
testing. `/dev/net` has the address. The board answers pings itself, and its one other
service is SSH. TCP was measured at 94 to 314 KB/s to the board, 284 the median, and 243 to
372 KB/s from it.

In Wi-Fi mode the board can be used with `ssh`. Logging in is by key only, as `root`; there
is no password. Make a key on the PC, and put its public half on the card from the
console on USB, or with the card in the PC, in `root/.ssh/authorized_keys`:

    ssh-keygen -t ed25519 -f ~/.ssh/espressotang

`sshd` starts by itself once there is a network, about ten seconds after power-up, and
shows the command to use and its host key's fingerprint on the console. Compare that
with what `ssh` shows the first time. Without a key in the file it does not start.

    ssh -i ~/.ssh/espressotang root@ADDRESS

What it gives is the board's one console, the same as the screen's and USB's, so a
program that was running is still there, and goes on if the connection breaks. There is
one user at a time: a new login ends the one before. `exit` ends the connection. The
console stays 90 columns by 35 lines whatever the window's size, and what is shown over
SSH is what others see on the screen. There is no `scp`, no `sftp`, no forwarding and no
`ssh board COMMAND`. Only plain `ssh-ed25519` keys count, without options before them. The
client must know strict key exchange, which OpenSSH has since 9.6; `ssh-keyscan` does not
do it. OpenSSH 10.1 and later warn that the key exchange is not post-quantum, which is so:
it is curve25519-sha256. The host key is in `/etc/ssh` on the card, not encrypted, so
whoever has the card has it. Logins are in `/tmp/sshd.log`. `kill` stops the server until
the next power-up, or until `sshd &`.

The dock's USB-A port that is wired to the FPGA is an I2C bus, with SDA on D+ and SCL on
D-, for an Adafruit DS3231 clock and, behind it on the same wires, Adafruit's Wii Nunchuck
adapter. Nothing else is needed between them. Plug them in with the power off. The board takes
its time from the clock when it starts, and files on the card get it. `date` shows it, and
`date -s "2026-12-25 19:30:00"` sets both, in UTC; `/dev/rtc` is the clock itself, in
seconds since 1970. `wii` shows what the controller in the adapter sends. A Classic Controller
is also a gamepad, with its sticks' middle taken as it is plugged in; a nunchuck is not.
`i2c` says how the bus is, `i2c scan` lists the addresses that answer, and `i2c test 30`
reads the clock for that long and compares. USB devices do not work in that port.

The status LED is white when the system starts. `led COLOUR` changes it, to a name such
as `red`, `dim` or `off` or to six hex digits such as `ff8000`, and `led` says what it
is; programs use `/dev/led`. The other RGB LED belongs to the battery charger. The
RECONFIG button beside the battery and speaker connectors restarts the board: the FPGA
loads its core again and that starts the card's kernel. Its pin cannot be read by the
core. It is not a clean restart, so what was not yet stored on the card is lost; `restart`
is.

`core FILE` gives the FPGA to another core, from a file on the SD card that
`tools/core_file.py CORE.fs FILE` made on the PC. EspressoOS checks the file, stores what
is unsaved and stops; the BL616 then reads the file itself, only reads, checks it again,
and loads it, which takes about 8 seconds. If the file is no good by then, EspressoOS
starts again; if the FPGA refuses the core twice, the second time sent more slowly, it
goes back to the core in its flash, which is never changed. The RECONFIG button brings
EspressoOS back, as do a power cycle and, with the PC on the OTG port, `tools/bl616.py
reload`. Only root can use it, and the board must be on a wall supply. `bt core` says how
the last one went. A core for the GW5AST-138 of version C is taken; it gets the pins, the
DDR3 and the card as they are.

The BL616 starts its console and updater before the radio. If Wi-Fi has failed to start
twice in a row, Bluetooth starts instead until `wifi on`. If Bluetooth has, neither does
until `bt radio on`, so a bad firmware can still be replaced over USB.

`/dev/random` gives random bytes for keys, made with SHA-256 from the BL616's hardware
generator. That sends its bytes only in Wi-Fi mode, so a read waits for the first ten
seconds or so there, and for ever with Bluetooth; Ctrl-C ends it. `/dev/share` is the
console for one more user: reading it gives what the console shows, from a little
before, and what is written to it is typed, except Ctrl-\. A second reader takes the
first one's place, and the shell's exit ends the reading.

The screen shows what the USB console does: 90 columns by 35 lines at 1280x720, in
the Lumen font at twice its size, with a margin of 10 pixels, colours and no history. A crash's last words
stay on it. Programs are told its size, so a USB terminal of another width shows
long lines being edited wrongly.

A program can have the screen instead of the console by opening `/dev/fb`, one at a time:
1280x720 pixels of 32 bits, in two pages that change between frames, which it draws in
directly. The console gets the screen back when the program ends, however it ends, with
what was said meanwhile. `fbtest` shows a test picture until HOME or Ctrl-C.

`play FILE.wav` plays a WAV file of 16 or 24 bits, as loud as Settings, Audio in the launcher
has it, or `-v PERCENT`; with `-l` over and over without a gap; `play -t HZ` a tone. A program writes pairs of 16-bit samples to `/dev/dsp`,
one program at a time, and sets the rate and volume by ioctl: `userland/c/espresso.h` has it for C.
It comes from HDMI, from a Pmod I2S2 in PMOD0 and, left and right mixed, from the board's speaker. Volume in Settings,
Audio, is for all three, in the launcher, in programs and in games.
The speaker and the I2S2 need the core of log 64 or later in the FPGA's flash.

Programs in C are in `userland/c`, a file each, and get newlib from the RISC-V GCC in
the Tang-Build checkout beside this one; `espresso.h` has the screen, the gamepads and the
clock, and directories and starting other programs are as on Unix. What they are linked with is under GPL-2.0-or-later or freer, so that a program
under version 2 alone can be one. `sleep_ms` can end up to 10 ms early, a tick of the kernel.

`launcher` is [retro-go](https://github.com/ducalex/retro-go)'s, for choosing a game with a
gamepad: a tab for each system there is a program for, favourites and what was played
last. Games go into `/sd/media/nes`, `/sd/media/snes`, `/sd/media/n64`, `/sd/media/gb` and `/sd/media/gbc`, in folders if you like, and may be zipped; a cover is a
PNG in `/sd/launcher_media/artwork/nes`, or `snes`, `n64`, `gb` or `gbc`, of the same name, best up to 250x190, shown at twice its size.
`tools/covers.py CARD`, with the card in the PC, gets the games' boxes from
[libretro-thumbnails](https://github.com/libretro-thumbnails) for it; they belong to the games' publishers and are not in this repository. Choosing
one runs `nes GAME`, `snes GAME`, `n64 GAME` or `gbc GAME`, and after the game the launcher comes back at the same place. Resume game
goes on from the game's save state, and Delete save erases its battery save but not that state;
each can be chosen only if there is one. Its
settings and lists are in `/etc/launcher`, the settings as retro-go's JSON: `global.json` has
what is one for all programs and `launcher.json` the launcher's own. Settings, on HOME, has the
menus. With "Autostart", in General there,
the board starts with the launcher, and Quit in Settings, or Ctrl-C at the console, leads to the shell.
Reset settings, in General too, asks, erases all the settings, those of the games with them, and starts the launcher
again; the favourites, what was played last and the saves stay.

Behind the launcher plays one of the WAV files in `/sd/launcher_media/music`, over and over until the board is started
again, and then the next by name; after a game it is the same one, from its beginning. Music in Settings, Audio, turns it
off, and About the music shows `/sd/launcher_media/music/credits.txt`. The music is not part of this repository.
`tools/music_files.sh` makes both from the album
[A Bag of Chips \[Vol.3\]](https://zanelittle.bandcamp.com/album/a-bag-of-chips-vol-3) by Zane Little, which is under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

| pad | keyboard or USB console | |
|---|---|---|
| cross or left stick | arrows | move; left and right go a page |
| A | Enter | open, choose |
| B | Esc or Backspace | back |
| - and + | Shift-Tab and Tab | the tabs |
| HOME | m | Settings; again to close it |

`nes GAME` plays a `.nes`, or a `.zip` with one, of at most 2 MB on
[TinyNES](https://github.com/aquasock/TinyNES), an FPGA core and a player that are on the card as
`/sd/cores/tinynes.core` and `/sd/cores/tinynes.play`. This system stops for it. The BL616 loads
the core, gives it the player and the game, and has the FPGA load its flash again when the
game is left with HOME and - held together, or if anything fails; RECONFIG works too. The
launcher is then started again if the game was chosen there: what is in `/etc/next`, a line
for the program and one for each argument, runs once before the shell. From the
launcher to the game and back the screen is black, not the console, unless something fails; so it is at
the start with "Autostart", for 15 seconds at most. `bt core` says how the
last game ended. It needs the wired pad, and the board started on a wall supply. The sound comes over
HDMI, from a Pmod I2S2 in PMOD0, the socket nearer the USB-A ports, and from a speaker on the lower two
contacts of the battery and speaker connector; the upper two are the battery's.

A cartridge's battery save is kept in `/sd/media/saves/nes` as the game's name with `.sav`, and one save
state a game in `/sd/media/states/nes` with `.state`; TinyTang's files have the same contents. HOME with L
saves the state and HOME with R loads it; the picture then says "State Saved" or "State Loaded" for a second. `nes --resume GAME` goes on from the state: the BL616
presses HOME and R, as a Bluetooth pad, until the player says that it has loaded it. The battery save comes out of the game only when it is
left with HOME and -, not with RECONFIG. The BL616 holds both until EspressoOS is back, when `nes --saves`,
started by way of `/etc/next`, puts them on the card, so switching the power off before that loses
them. If they cannot be written it says so, and `nes --saves` tries again, until the next game. A
battery save of the wrong size for its game stops the game from starting, so that it is not replaced.

`gbc GAME` does the same for a Game Boy's or a Game Boy Color's game, a `.gb`, a `.gbc` or a `.zip` with one, of at
most 4 MB, on [TinyGBC](https://github.com/aquasock/TinyGBC): `/sd/cores/tinygbc.core` and `/sd/cores/tinygbc.play`.
The saves and states of a game under `/sd/media/gb` are in `/sd/media/saves/gb` and `/sd/media/states/gb`, those of any
other in the folders `gbc`. A cartridge with a clock, such as Pokemon Gold's, has it in a `.rtc` beside its save; it
goes on while the board is off, and needs the date: without one, as with no DS3231, the game's clock is not
kept. The BL616 has only so much
memory until the saves are on the card, about 130 KB with Wi-Fi: the states of the few cartridges with 64 KB
or more of their own memory may not fit, and then the battery save comes first and the launcher's screen says
that the state was not kept.

`snes GAME` plays a Super Nintendo's game, a `.sfc`, a `.smc` or a `.zip` with one, of at most 8 MB, on
[TinySNES](https://github.com/aquasock/TinySNES), all of which is in its core, `/sd/cores/tinysnes.core`: there is no player
and there are no save states. `snes` makes `/sd/cores/tinysnes.game` of the game, a second copy on the card until the next one:
unzipped, without a copier's header, and with the cartridge's own header in front, in which it mends what
the core would misread. The BL616 sends that to the core at 200 KB a second, so a game of 4 MB takes half a minute to
start, while the core shows coloured bars. A cartridge with an SA-1, S-DD1, Cx4, OBC1, SPC7110, S-RTC or ST01x chip is refused with its
name; the DSP and SuperFX ones play. A game that insists on a European console may stop at its own message. The battery save is
in `/sd/media/saves/snes`, and is read out of the cartridge only when the game is left with HOME and -:
RECONFIG, or switching the power off, loses what was saved since the start. Its memory is set aside in the BL616 before the game starts, and if there is
too little the game does not start.

`n64 GAME` plays a Nintendo 64's game, a `.z64`, `.n64` or `.v64` or a `.zip` with one, of at most 64 MB, on
[EspressoN64](https://github.com/aquasock/EspressoN64), which plays some of them; its README has a list. All of it is in its core,
`/sd/cores/n64.core`, but for the program that the core's AE350 runs as the console's RSP: that is in `/sd/cores/n64.program`, and `n64` puts
it behind the game in `/sd/cores/n64.game`, a second copy on the card until the next one. The core reads that from the card by itself,
told by the BL616 where it lies, while it shows a blue screen. An older core, or one that finds something wrong with the card, is sent it by the BL616 at about 390 KB a second:
a game of 8 MB then starts after 40 seconds and one of 64 after some three and a half minutes. Those are also the times `n64` still announces. The game is left with HOME and -. What it saves in, EEPROM, SRAM or Flash, is known from a list in `n64.program`, by the
cartridge's number; a game that is not in it is given SRAM. The battery save is in `/sd/media/saves/n64`, laid out as MiSTer's are. The BL616 fetches it every three seconds
if the game has written something, so RECONFIG loses only the last seconds, or with a save of 128 KB, for which the BL616 has no memory twice, all since the start if it is pressed just while one is fetched; switching the power off before the launcher is back loses all since the start.
The Controller Pak is not there, and there are no save states. The saves and the buttons need a core, an `n64.program`, a BL616's firmware and an `n64` that are all
of this version.

The volume, down to Mute, is under Audio in the launcher's Settings and is for every emulator but the N64's: "Volume" in
`global.json`, in percent, 100 if it is not there. NES has the aspect ratio, one of 24 palettes and
which button of the pad is which of the NES's, for each player; a button picked that is in use
changes places with the other. The left stick always steers, and HOME's combinations stay; L or R
with a job of its own does that as well when it is pressed with HOME.
They are in `/etc/launcher/nes.json`, `nes` reads both files for every game, and what is not there or
makes no sense is as TinyNES has it. GBC, for both of its pages, has the palette of the Game Boy's games, which have no
colours of their own, the correction of the Color's colours to how its screen showed them, and the buttons, in `gbc.json`. SNES has
the aspect ratio, whether the fifteen lines are shown that some games have under the usual 224, and the twelve buttons, for both players alike, in `snes.json`. N64 has the buttons, in `n64.json`: the right stick
is always the four C buttons, C Up has no button of its own until it is given one, and ZR is a second Z unless it is given something else. A change is for the next game started.

From checkouts of TinyNES, TinyGBC, TinySNES and EspressoN64 beside this one, the files are made with

```sh
tools/core_file.py ../TinyNES/build/ae350_soc/ae350_soc.fs tinynes.core
tools/player_file.py ../TinyNES/build/firmware/apps/nes_play/tinynes-play.elf tinynes.play
tools/core_file.py ../TinyGBC/build/ae350_soc/ae350_soc.fs tinygbc.core
tools/player_file.py ../TinyGBC/build/firmware/apps/gb_card/tinygbc-play.elf tinygbc.play
tools/core_file.py ../TinySNES/build/tinysnes/tinysnes.fs tinysnes.core
tools/core_file.py ../EspressoN64/build/study_ae350/pnr/sSEED/n64.fs n64.core
../EspressoN64/tools/launcher_file.py n64.program
```

`make` gets retro-go from GitHub the first time; `userland/launcher` has only what is
changed for this system. `LAUNCHER_LOG=1`, exported, has it say what it does.

These use the USB console. With `BOARD=ADDRESS` in front, `shell_test`, `card_test`,
`i2c_test`, `listen_test`, `line_test` and `starts_test` go over SSH instead. The key is
`~/.ssh/espressotang`, or the one that `KEY` names.

`tools/shell_test.py` tests the shell, its programs and the kernel under them on the
board in about a minute. `tools/sd_test.py` tests the SD card driver, with the test
files on the card; it writes only to free sectors and puts them back.
`tools/fb_test.py` tests `/dev/fb` and the C library, and `tools/launcher_test.py` the launcher.
`tools/sound_test.py` tests the sound by recording it from an HDMI capture device on the PC,
`tools/music_test.py` the launcher's music in the same way, and
`tests/sound/run.sh` the conversion of sample rates on the PC.
`tools/card_test.py` tests `/sd` from the shell, and leaves files on the card for a PC
to check. `tests/fat32/run.py` tests the FAT32 code on the PC against Linux and
`fsck.fat`, with power cuts in the middle of writes. `tools/i2c_test.py` tests the
clock and the Wii adapter, and on the PC `tests/clock/run.py` the clock's dates and
`tests/pad/run.py` how a Classic Controller becomes a gamepad.
`tools/home_test.py` tests what is kept on the card, over several restarts, and `tools/starts_test.py` the record of
starts, and `tests/elf` (`cargo run --release` there) tests the program loader on the
PC. `tools/start_test.py <core.fs>` tests how the board starts by itself, and on the PC
`tests/boot/run.py` tests the boot ROM's side of the card and `fpga/core/sim/hand_over.sh`
the start of the processor. `fpga/core/sim/hdmi.sh` compares the HDMI transmitter with the
one it came from. `tests/screen/run.py` compares the screen's terminal with pyte on the
PC, and `tools/line_test.py` types at the board's prompt over lines that wrap; both need
pyte (`pip install pyte`). `tests/link/run.py` compares the kernel's, the BL616's and
`tools/bl616.py`'s sides of the link on the PC, and `tests/bluetooth/run.py` tests the
keyboard's keys, the BL616's storage, with power cuts, and which radio starts. The first
also tests Ethernet frames cut into messages, and that the BL616 never sends more than the
FPGA's buffer holds. `tools/share_test.py` tests `/dev/share` and `/dev/random` on the
board, `tests/share/run.py` the code under them on the PC, and `tools/listen_test.py`, in
Wi-Fi mode, takes connections from the PC. `tests/core/run.py` runs the BL616's loading of
cores on the PC, with a card and an FPGA that fail when asked, and `tests/play/run.py` what it
does for a game and its saves, against a TinyNES, a TinyGBC, a TinySNES or an EspressoN64 that takes and sends them as the real ones do. `tests/nes/run.py` and `tests/gbc/run.py`
test how `nes` and `gbc` read their settings, `tests/snes/run.py` that and what `snes` makes of a game, `tests/n64/run.py` the same of `n64`, and `tests/ssh/login.py` tests when the tools may type at a login over Wi-Fi, `tests/ssh/run.py` the SSH code on the PC with OpenSSH's client and a hostile one, and `tools/ssh_test.py`
the board's server.

With a card in, `/root` is `/sd/root` and `/etc` is `/sd/etc`. Settings are
created only if they are missing. Programs in `/sd/bin` run by name; those of the
kernel, in `/bin`, come first. Without a card all this is in memory.
`/sd/starts.txt` gets a line at every start of the system and keeps the last
hundred.

## Project records

`.ai/core.db` is a SQLite database holding the project's directives, work log
and reference records. `.ai/bootstrap.md` says how to read it.

## Licence

GPL-3.0-or-later, GPL-2.0-or-later in `userland/c`, and GPL-2.0-only for the launcher, a
separate program: `userland/launcher/COPYING`. See `LICENSE` and `THIRD_PARTY.md`. The code in `bl616/` may also
be linked with Bouffalo's closed libraries: `bl616/LICENSE-EXCEPTION`.
