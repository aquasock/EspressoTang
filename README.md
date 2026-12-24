# EspressoTang

EspressoOS, a Unix-like operating system in `no_std` Rust, for the Sipeed Tang
Console 138K.

**Status: planning. There is no code here yet and nothing has run.**

## The idea

- **AE350** (the RISC-V core inside the GW5AST-138 FPGA) runs the EspressoOS
  kernel and its programs from the board's DDR3.
- **BL616** runs [TinyTang](https://github.com/aquasock/TinyTang) and serves the
  kernel: it loads the FPGA core, starts the kernel, and provides the SD card,
  keyboard and mouse.
- **FPGA fabric** carries the DDR3 controller and the HDMI framebuffer, starting
  from [TinyVCMI](https://github.com/aquasock/TinyVCMI)'s.

The kernel source is
[EspressoWatch](https://github.com/aquasock/EspressoWatch), a port of
[EspressoOS](https://github.com/JorgeGBeltre/EspressoOS) to the ESP32-S3.

## First milestone

1. A minimal Rust kernel boots from DDR3 and prints over the UART.
2. The machine timer switches between two tasks.
3. One EspressoOS program, `sh`, runs over the UART.

## Licence

GPL-3.0-or-later; see `LICENSE` and `THIRD_PARTY.md`.
