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
