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

- `smoltcp`, the TCP/IP stack, Copyright (C) whitequark@whitequark.org, 0BSD, and
  what it uses: `managed`, 0BSD; `heapless`, `hash32`, `stable_deref_trait`,
  `bitflags` and `cfg-if`, Apache-2.0 or MIT; `byteorder`, MIT or Unlicense
- `linked_list_allocator`, Copyright (c) 2016 Philipp Oppermann, Apache-2.0 or
  MIT
- `portable-atomic` and `portable-atomic-util`, Apache-2.0 or MIT
- `sha2`, SHA-256, by the RustCrypto Developers, and what it uses: `digest`,
  `block-buffer`, `crypto-common` and `cpufeatures`, Apache-2.0 or MIT; `typenum`,
  the same; `generic-array`, MIT

## The SSH server

`userland/ssh/src/wire.rs` and `cipher.rs` are after EspressoOS's
`kernel/src/drivers/ssh/proto.rs` and `crypt.rs`, v0.1.3 (commit `2489577`), under the
MIT licence above. The rest of it is this project's own.

Rust crates linked into `sshd`, unmodified, at the versions in `userland/Cargo.lock`:

- `curve25519-dalek`, `ed25519-dalek` and `subtle`, BSD-3-Clause, below
- `chacha20`, `poly1305` and `sha2`, by the RustCrypto Developers, and what they use:
  `cipher`, `inout`, `universal-hash`, `opaque-debug`, `digest`, `block-buffer`,
  `crypto-common`, `cpufeatures`, `ed25519`, `signature` and `zeroize`, Apache-2.0 or MIT;
  `typenum` and `cfg-if`, the same; `generic-array`, MIT

The first line is `ed25519-dalek`'s, the next two are `subtle`'s and the two after them
`curve25519-dalek`'s; the terms are the same for the three:

```
Copyright (c) 2017-2019 isis agora lovecruft. All rights reserved.
Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.
Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved.
Copyright (c) 2016-2021 isis agora lovecruft. All rights reserved.
Copyright (c) 2016-2021 Henry de Valence. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

========================================================================

Portions of curve25519-dalek were originally derived from Adam Langley's
Go ed25519 implementation, found at <https://github.com/agl/ed25519/>,
under the following licence:

========================================================================

Copyright (c) 2012 The Go Authors. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google Inc. nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## The FPGA core, from TinyVCMI (GPL-3.0-only)

`fpga/core/` is copied from [TinyVCMI](https://github.com/aquasock/TinyVCMI) at
commit `142f3db`: its AE350 system, DDR3 controller, video and audio units, boot
ROM (`boot/`) and build tools (`tools/`, `build.sh`). TinyVCMI is distributed
under the GNU GPL version 3 only, so those files, and an FPGA image built from
them, are too. Several of them came to TinyVCMI from TinyNES (`f0f8501` and
`7013393`) and TinyExult (`5983891`), as their headers say.

Changed here: `rtl/ae350_sys.sv` and `rtl/top.v` (the SD card added, the blitter
left out), and for the clocks `rtl/ahb_ram.sv`, `rtl/ddr3_bist.v`,
`rtl/ddr3_ctl.v`, `rtl/video_ddr3.v`, `rtl/wr_core.v` and `rtl/hdmi/`; `top.cst`,
`build.sh`, `boot/Makefile`, `tools/ae350_place.py`, `tools/reuse_place.py` and
`tools/ae350_clock_check.py`.

`rtl/exts_sd.sv`, `rtl/sd_host.v`, `rtl/sd_buffer.v`, `rtl/ahb_relay.v`,
`tools/half_cycle_check.py` and `sim/` are this project's own; each file names its
licence, GPL-3.0-only or GPL-3.0-or-later.

## hdl-util's HDMI transmitter (MIT)

`fpga/core/rtl/hdmi/`, Copyright (c) 2019 Sameer Puri, from
<https://github.com/hdl-util/hdmi> through TinyNES, TinyExult and TinyVCMI. Its
licence is `fpga/core/rtl/hdmi/LICENSE-MIT`. `hdmi_silent.sv` there is TinyNES's,
GPL-3.0-only. `hdmi.sv` was changed here, for the pixel clock's timing.

## Lumen typeface (SIL OFL 1.1)

The screen's font, `kernel/src/screen/lumen.rs`, is a bitmap table derived from the
Lumen typeface, a 5x7 dot-matrix face by Ahmed Nader, published through Podzi Font
Studio. It is EspressoWatch's `font_lumen.rs`, unchanged: a Modified Version in the
OFL's sense, a change of format. It stays under the OFL; the code that draws it is
under the GPL. No Reserved Font Name is declared.

The launcher's fonts "Lumen 10" and "Lumen 20" are the same table in another format, the
second with every dot twice as large. `userland/launcher/lumen.py` makes them from it, and
they stay under the OFL too.

Source: <https://fontstudio.podzi.app/fonts/lumen/>, `lumen-variable.ttf` 1.000,
SHA-256 `91b8bc1327b7b0b060a520c0c6debcc14dd47227a2a160a28301f1829947dd4c`

Copyright 2026 The Lumen Project Authors. This Font Software is licensed under
the SIL Open Font License, Version 1.1.

```
-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply to any
document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may include
source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical writer or
other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining a copy
of the Font Software, to use, study, copy, merge, embed, modify, redistribute,
and sell modified and unmodified copies of the Font Software, subject to the
following conditions:

1) Neither the Font Software nor any of its individual components, in
Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or in
the appropriate machine-readable metadata fields within text or binary
files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any Modified
Version, except to acknowledge the contribution(s) of the Copyright
Holder(s) and the Author(s) or with their explicit written permission.

5) The Font Software, modified or unmodified, in part or in whole, must be
distributed entirely under this license, and must not be distributed under
any other license. The requirement for fonts to remain under this license
does not apply to any document created using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF COPYRIGHT, PATENT,
TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE COPYRIGHT HOLDER BE LIABLE
FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, INCLUDING ANY GENERAL, SPECIAL,
INDIRECT, INCIDENTAL, OR CONSEQUENTIAL DAMAGES, WHETHER IN AN ACTION OF
CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF THE USE OR INABILITY TO USE
THE FONT SOFTWARE OR FROM OTHER DEALINGS IN THE FONT SOFTWARE.
```

The box and arrow glyphs in `kernel/src/screen/boxes.rs` and `arrows.rs` are
EspressoWatch's own artwork, GPL-3.0-or-later, and not part of Lumen.

## The C library under the programs in C

The programs of `userland/c` are linked with newlib 4.5.0 and libgcc as they come,
compiled, with the xPack GNU RISC-V GCC 15.2.0-1; neither is copied here. newlib is
Copyright (c) Red Hat, Inc., the Regents of the University of California and others,
under BSD and similar permissive licences: `COPYING.NEWLIB` in the toolchain's
`distro-info/licenses/newlib-4.5.0.20241231` has all of them, and must go with a
compiled kernel, which has these programs in it. libgcc is Copyright (c) Free Software
Foundation, Inc., GPL-3.0-or-later with the GCC Runtime Library Exception.

## The launcher, from retro-go (GPL-2.0-only)

`/bin/launcher` is the launcher of [retro-go](https://github.com/ducalex/retro-go) by Alex
Duchesne (ducalex), its interface designed by Pelle7 of Go-Emu, at commit
`4ced120669750ca7228fd0414211430c1d923166`, under the GNU General Public License, version
2: `userland/launcher/COPYING`. It is changed here; the changes are in
`userland/launcher`, under the same licence, and `userland/launcher/get.sh` makes the whole
source. It is a program of its own, and is not linked with anything under GPL-3.0; a
compiled kernel only carries it, as it does the others in `/bin`.

retro-go has in it, and so has the launcher:

- the logos and backgrounds of its default theme, and an hourglass from icons8.com, free
  to use as its file says
- `font8x8` by Daniel Hepper, public domain
- DejaVu Sans and Bitstream Vera Sans Bold as bitmaps, below; the names are its makers'
- cJSON, lodepng and miniz, below

DejaVu's changes to Vera are in the public domain. Vera's notice:

```
Copyright (c) 2003 by Bitstream, Inc. All Rights Reserved. Bitstream Vera is
a trademark of Bitstream, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of the fonts accompanying this license ("Fonts") and associated
documentation files (the "Font Software"), to reproduce and distribute the
Font Software, including without limitation the rights to use, copy, merge,
publish, distribute, and/or sell copies of the Font Software, and to permit
persons to whom the Font Software is furnished to do so, subject to the
following conditions:

The above copyright and trademark notices and this permission notice shall
be included in all copies of one or more of the Font Software typefaces.

The Font Software may be modified, altered, or added to, and in particular
the designs of glyphs or characters in the Fonts may be modified and
additional glyphs or characters may be added to the Fonts, only if the fonts
are renamed to names not containing either the words "Bitstream" or the word
"Vera".

This License becomes null and void to the extent applicable to Fonts or Font
Software that has been modified and is distributed under the "Bitstream
Vera" names.

The Font Software may be sold as part of a larger software package but no
copy of one or more of the Font Software typefaces may be sold by itself.

THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF COPYRIGHT, PATENT,
TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL BITSTREAM OR THE GNOME
FOUNDATION BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, INCLUDING
ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL DAMAGES,
WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF
THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM OTHER DEALINGS IN THE
FONT SOFTWARE.

Except as contained in this notice, the names of Gnome, the Gnome
Foundation, and Bitstream Inc., shall not be used in advertising or
otherwise to promote the sale, use or other dealings in this Font Software
without prior written authorization from the Gnome Foundation or Bitstream
Inc., respectively. For further information, contact: fonts at gnome dot
org.
```

cJSON:

```
Copyright (c) 2009-2017 Dave Gamble and cJSON contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

lodepng:

```
Copyright (c) 2005-2018 Lode Vandevenne

This software is provided 'as-is', without any express or implied
warranty. In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

    1. The origin of this software must not be misrepresented; you must not
    claim that you wrote the original software. If you use this software
    in a product, an acknowledgment in the product documentation would be
    appreciated but is not required.

    2. Altered source versions must be plainly marked as such, and must not be
    misrepresented as being the original software.

    3. This notice may not be removed or altered from any source
    distribution.
```

miniz:

```
Copyright 2013-2014 RAD Game Tools and Valve Software
Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC

All Rights Reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

## The BL616's firmware

`bl616/` is this project's own, but for these:

- `src/update.c` and `src/usb.c` follow [TinyTang](https://github.com/aquasock/TinyTang)'s
  `tang_fw_update.c` and `usb_cdc_bl616.c`, and `usb_config.h` is TinyTang's. TinyTang
  is distributed under the MIT License, below.
- `jtag/` is after nand2mario's "GPIO JTAG programmer for Gowin GW5A and GW2A",
  (c) 2025.2, Apache-2.0, itself based in part on openFPGALoader by Gwenhael
  Goavec-Merou, as TinyTang has it in `ports/bl616/tang_jtag_programmer.c`. It is
  changed here, as its files say, and stays under Apache-2.0: `bl616/jtag/LICENSE`.
- `bluetooth/` is TinyTang's Bluetooth host for keyboards, mice and gamepads, from
  its `ports/bl616` at commit `0192ae9` and changed here, under the same licence;
  `port.h` there is this project's own. `src/crash.c` follows its `tang_crash.c`.
- `FreeRTOSConfig.h` is from an example in Bouffalo's SDK. It is Copyright (C) 2019
  Amazon.com, Inc. or its affiliates, under the MIT License, in the file.
- `wifi/port.c` is made from `wl80211_platform.c` and `lwip.c` of Bouffalo's SDK,
  Copyright (c) Bouffalo Lab, Apache-2.0.
- `mbedtls_sample_config.h` is from an example in the SDK, Copyright The Mbed TLS
  Contributors, Apache-2.0.

The image is built with [Bouffalo's SDK](https://github.com/bouffalolab/bouffalo_sdk)
2.3.36, which is not copied here: Bouffalo's drivers (Apache-2.0), CherryUSB,
Copyright (c) 2022 sakumisu (Apache-2.0), the FreeRTOS kernel (MIT), and a
Bluetooth host derived from the Zephyr Project's, Copyright (c) Intel Corporation,
Nordic Semiconductor ASA and others (Apache-2.0). For Wi-Fi's passwords and keys it
has parts of wpa_supplicant, Copyright (c) Jouni Malinen and others, used under its
BSD licence, and Mbed TLS (Apache-2.0).

Some of the SDK's libraries, the Bluetooth controller and most of Wi-Fi among them, come only in
compiled form. `bl616/LICENSE-EXCEPTION` names them, and permits linking this
project's GPL code in `bl616/` with them. It covers nothing outside `bl616/`.

```
MIT License

Copyright (c) 2026 the TinyTang contributors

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
