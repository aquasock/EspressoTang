# EspressoTang

EspressoOS, a Unix-like operating system in `no_std` Rust, for the Sipeed Tang
Console 138K.

**Status: the board starts by itself, the core from its flash and the kernel from
the SD card. `sh` and some forty small programs run on the AE350, with the
console on HDMI and over USB. The card's FAT32 volume is at `/sd`, and `/root` and
`/etc` are kept on it. Bluetooth keyboards, mice and gamepads work, and so does
Wi-Fi.**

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
  leaves the SD card to the FPGA, passes the console to a PC, brings Bluetooth
  keyboards, mice and gamepads, answers EspressoOS as `/dev/bl616` and replaces
  itself over USB. For Wi-Fi it is a modem: it joins the network and passes
  Ethernet frames on. TCP/IP is EspressoOS's, and nothing on the BL616 listens.

Loading another core, such as TinyNES, replaces the whole FPGA and so ends
EspressoOS until its own core is loaded again.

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
HDMI, and the BL616's firmware with Bluetooth and Wi-Fi. Next: Bluetooth and Wi-Fi
measured together; then the I2C controller and clock.

## Building and running

`make` builds `userland/` and then the kernel, which carries the programs and
unpacks them into `/bin`. It needs Rust's stable toolchain and Python 3.

`fpga/core/build.sh build/core/a1 1 2 3 4 5 6 7 8 9 10 11 12` builds the FPGA
core, one placement for each seed, in about an hour. It needs TinyVCMI and
Tang-Build beside this repository. Use a seed reported as PASS; with seeds 1 to 12 that was seed 8.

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
live. The pairings are in the BL616's own flash, which updates leave alone.

`wifi scan` lists the Wi-Fi networks in range, and `wifi join NAME` asks for the
password, joins and gets an address. From then on the board joins that network by
itself, some ten seconds after power-up. `wifi` shows how it is, `wifi off` and
`wifi on` leave and join it, and `wifi forget` removes it. Until one is joined Wi-Fi
is never started. `wifi country CC` says whose radio rules to keep to; it is US
unless set. The BL616 has 2.4 GHz only. The network's password is in the BL616's
flash as it is, not encrypted: whoever has the board can read it. A network that was
joined with a password is not used if it no longer asks for one.

`ping HOST` tests the way to another machine, by name or address, and `nc HOST PORT`
opens a TCP connection. Programs have EspressoWatch's sockets, for TCP, UDP and ICMP
over IPv4; they can connect but not yet listen. `/dev/net` has the address. The board
answers pings itself, and has no other service. With no Bluetooth device connected TCP
was measured at 170 to 330 KB/s to the board and 115 to 330 KB/s from it. The two share
an antenna, so a connected keyboard or gamepad makes it slower. Beside Wi-Fi the firmware
gives links that are running a low priority and has gamepads report every 15 ms; that is
in log 20 and still to be tested as a whole. `bt air` shows the priorities.

The BL616 starts its console and updater before either radio. If Bluetooth has failed
to start twice in a row, it stays off at power-up until `bt radio on`, and Wi-Fi the
same until `wifi on`, so a bad firmware can still be replaced over USB.

The screen shows what the USB console does: 91 columns by 36 lines at 1280x720, in
the Lumen font at twice its size, with colours and no history. A crash's last words
stay on it. Programs are told its size, so a USB terminal of another width shows
long lines being edited wrongly.

`tools/shell_test.py` tests the shell, its programs and the kernel under them on
the board in about a minute. `tools/sd_test.py` tests the SD card driver, with the
test files on the card; it writes only to free sectors and puts them back.
`tools/card_test.py` tests `/sd` from the shell, and leaves files on the card
for a PC to check. `tests/fat32/run.py` tests the FAT32 code on the PC against
Linux and `fsck.fat`, with power cuts in the middle of writes.
`tools/home_test.py` tests what is kept on the card, over several restarts, and
`tools/starts_test.py` the record of starts, and
`tests/elf` (`cargo run --release` there) tests the program loader on the PC.
`tools/start_test.py <core.fs>` tests how the board starts by itself, and on the
PC `tests/boot/run.py` tests the boot ROM's side of the card and
`fpga/core/sim/hand_over.sh` the start of the processor. `fpga/core/sim/hdmi.sh`
compares the HDMI transmitter with the one it came from.
`tests/screen/run.py` compares the screen's terminal with pyte on the PC, and
`tools/line_test.py` types at the board's prompt over lines that wrap; both need
pyte (`pip install pyte`). `tests/link/run.py` compares the kernel's, the BL616's
and `tools/bl616.py`'s sides of the link on the PC, and `tests/bluetooth/run.py`
tests the keyboard's keys and the BL616's storage, with power cuts. The first also
tests Ethernet frames cut into messages, and that the BL616 never sends more than the
FPGA's buffer holds.

With a card in, `/root` is `/sd/root` and `/etc` is `/sd/etc`. Settings are
created only if they are missing. Programs in `/sd/bin` run by name; those of the
kernel, in `/bin`, come first. Without a card all this is in memory.
`/sd/starts.txt` gets a line at every start of the system and keeps the last
hundred.

## Project records

`.ai/core.db` is a SQLite database holding the project's directives, work log
and reference records. `.ai/bootstrap.md` says how to read it.

## Licence

GPL-3.0-or-later; see `LICENSE` and `THIRD_PARTY.md`. The code in `bl616/` may also
be linked with Bouffalo's closed libraries: `bl616/LICENSE-EXCEPTION`.
