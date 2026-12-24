# EspressoTang

EspressoOS, a Unix-like operating system in `no_std` Rust, for the Sipeed Tang
Console 138K.

**Status: planning. There is no code here yet and nothing has run.**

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
- **The BL616 is a peripheral.** Later it brings the Bluetooth keyboard, mouse
  and gamepads, perhaps Wi-Fi, and swaps in other FPGA cores. For the first
  milestone it is only the board's one-wire USB debugger, with no firmware of
  this project's.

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

After it, in order: an SD card controller in the FPGA, starting without a PC,
the console on HDMI, the I2C controller and clock, then Bluetooth through the
BL616.

## Project records

`.ai/core.db` is a SQLite database holding the project's directives, work log
and reference records. `.ai/bootstrap.md` says how to read it.

## Licence

GPL-3.0-or-later; see `LICENSE` and `THIRD_PARTY.md`.
