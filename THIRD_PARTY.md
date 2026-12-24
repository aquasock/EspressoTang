# Third-party notices

EspressoTang is distributed under the GNU General Public License, version 3 or
later. See `LICENSE`. This file preserves the notices of the components it
derives from, and grows as code is brought in.

## Upstream EspressoOS (MIT, preserved verbatim)

EspressoTang ports code from EspressoWatch, which descends from
EspressoOS. EspressoOS is distributed under the MIT License, reproduced here in
full for the upstream code the port carries, in `kernel/src/scheduler/`,
`kernel/src/syscall/`, `kernel/src/vfs/`, `kernel/src/fs/`,
`kernel/src/prelude.rs`, `kernel/src/user_heap.rs` and `userland/`.

```
MIT License

Copyright (c) 2026 Jorge Gaspar Beltre Rivera

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Upstream: https://github.com/JorgeGBeltre/EspressoOS

## Rust crates linked into the kernel

Used unmodified, from crates.io, at the versions in `Cargo.lock`:

- `linked_list_allocator`, Copyright (c) 2016 Philipp Oppermann, Apache-2.0 or
  MIT
- `portable-atomic` and `portable-atomic-util`, Apache-2.0 or MIT

## The FPGA core, from TinyVCMI (GPL-3.0-only)

`fpga/core/` is copied from [TinyVCMI](https://github.com/aquasock/TinyVCMI) at
commit `142f3db`: its AE350 system, DDR3 controller, video and audio units, boot
ROM (`boot/`) and build tools (`tools/`, `build.sh`). TinyVCMI is distributed
under the GNU GPL version 3 only, so those files, and an FPGA image built from
them, are too. Several of them came to TinyVCMI from TinyNES (`f0f8501` and
`7013393`) and TinyExult (`5983891`), as their headers say.

Changed here: `rtl/ae350_sys.sv` and `rtl/top.v` (the SD card added, the blitter
left out), `top.cst`, `build.sh`, `boot/Makefile`, `tools/ae350_place.py` and
`tools/ae350_clock_check.py`.

`rtl/exts_sd.sv`, `rtl/sd_host.v`, `rtl/sd_buffer.v` and `sim/` are this
project's own, GPL-3.0-or-later.

## hdl-util's HDMI transmitter (MIT)

`fpga/core/rtl/hdmi/`, Copyright (c) 2019 Sameer Puri, from
<https://github.com/hdl-util/hdmi> through TinyNES, TinyExult and TinyVCMI. Its
licence is `fpga/core/rtl/hdmi/LICENSE-MIT`. `hdmi_silent.sv` there is TinyNES's,
GPL-3.0-only.
