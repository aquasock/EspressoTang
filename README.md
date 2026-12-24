# EspressoTang

EspressoOS, a Unix-like operating system in `no_std` Rust, for the Sipeed Tang
Console 138K.

**Status: planning. There is no code here yet and nothing has run.**

## The idea

- **AE350** (the RISC-V core inside the GW5AST-138 FPGA) runs the EspressoOS
  kernel and its programs from the board's DDR3.
- **BL616** runs a small bridge firmware with no shell and no desktop. It loads
  the FPGA core, starts the kernel, and passes it the SD card, the Bluetooth
  keyboard and mouse, and the USB port. It is to be cut down from
  [TinyTang](https://github.com/aquasock/TinyTang)'s drivers.
- **FPGA fabric** carries the DDR3 controller and the HDMI framebuffer, starting
  from [TinyVCMI](https://github.com/aquasock/TinyVCMI)'s.

The kernel source is
[EspressoWatch](https://github.com/aquasock/EspressoWatch), a port of
[EspressoOS](https://github.com/JorgeGBeltre/EspressoOS) to the ESP32-S3.

EspressoOS is the only operating system the user sees. It replaces TinyDesk and
TinyDesk Shell on this board rather than running beside them.

## First milestone

TinyTang's existing firmware is used as the loader for this milestone only.

1. A minimal Rust kernel boots from DDR3 and prints over the UART.
2. The machine timer switches between two tasks.
3. One EspressoOS program, `sh`, runs over the UART.

## Licence

GPL-3.0-or-later; see `LICENSE` and `THIRD_PARTY.md`.
