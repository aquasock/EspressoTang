#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test what the system keeps on the card: /root, /etc and /sd/bin.

    tools/home_test.py [--kernel ELF]

Starts the kernel six times, with settings changed, damaged and missing. The
card's own hostname and profile are put back at the end.
"""
import argparse
import contextlib
import io
import re
import sys
import time

import one_wire


def main():
    one_wire.usb_only("it breaks the settings that logging in needs")
    parser = argparse.ArgumentParser()
    parser.add_argument("--kernel", default="target/riscv32imc-unknown-none-elf/release/espressotang")
    args = parser.parse_args()
    results = []

    def started(what, *commands, launcher=False):
        """Start the kernel and give it commands: (command, succeeds, pattern)."""
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            failed = one_wire.boot([args.kernel, "--run", "true"])
        print(said.getvalue())
        if failed:
            raise OSError(f"no shell: {what}")
        first = one_wire.LAUNCHER.search(said.getvalue().encode()) is not None
        if launcher is not None:
            results.append((f"{what}: the launcher {'first' if launcher else 'not first'}", first == launcher, ""))
        with one_wire.open_port(timeout=0.05) as ser:
            sh = one_wire.Shell(ser)
            for command, good, output in commands:
                start = time.monotonic()
                status, text = sh.run(command, 20)
                took = time.monotonic() - start
                text = text.replace("\r\n", "\n")
                ok = (good is None or (status == 0) == good) and re.search(output, text) and took < 3
                results.append((f"{what}: {command}", bool(ok), f"status {status}, {took:.1f} s: {text[-250:]!r}"))
            sh.run("sync")

    keep, settings = "/sd/test/keep", "/sd/retro-go/config/launcher.json"
    try:
        started("put aside",                    # the user's settings, which may have the launcher first
                (f"mkdir -p /sd/retro-go/config; test -e {settings}.kept || mv {settings} {settings}.kept", None, ""),
                launcher=None)
        started("fresh",
                ("grep /sd /proc/mounts", True, "/sd fat32"),
                ("grep root /proc/mounts", True, "fat32 /root fat32 rw"),
                ("grep etc /proc/mounts", True, "fat32 /etc fat32 rw"),
                ("ls /sd", True, r"(?s)(?=.*\bbin\b)(?=.*\betc\b)(?=.*\broot\b)"),
                ("cat /etc/hostname /etc/profile", True, r"\w"),
                (f"mkdir {keep}", None, ""),
                (f"echo '{{\"ColorTheme\": 1, \"StartWithBoard\" : 1}}' > {settings}", True, ""),
                (f"cp /etc/hostname {keep}/hostname; cp /etc/profile {keep}/profile", True, ""),
                ("cd; pwd", True, "/root"),
                ("echo kept > note; cat /sd/root/note", True, "kept"),
                ("cp /bin/ls /sd/bin/mylist; mylist /sd/test", True, r"hello\.txt"),
                ("which mylist", True, "/sd/bin/mylist"),
                ("env mylist /sd/test", True, r"hello\.txt"),
                # The kernel's own programs come first.
                ("cp /bin/false /sd/bin/ls; ls /sd/test", True, r"hello\.txt"),
                ("which ls", True, "(?m)^/bin/ls"),
                ("rm /sd/bin/ls", True, ""),
                ("nosuchprogram", False, "nosuchprogram"),
                # What is no program, 8 MB of it.
                ("/sd/test/pattern.bin", False, ""),
                ("/sd/test", False, ""),
                # One file by two names.
                ("cp /etc/hostname /sd/etc/hostname", False, "same file"),
                ("mv /etc/hostname /sd/etc/hostname", False, "same file"),
                ("wc -c /etc/hostname", True, r"[1-9]\d* /etc/hostname"),
                ("mkdir /sd/root/inside; rmdir /root/inside; ls /sd/root/inside", False, ""),
                ("wc -l /tmp/.sh_history", True, r"[1-9]"),
                ("cat /root/.sh_history", False, "cannot open|No such"),
                ("printf '/bin/touch\\n/tmp/first\\n/tmp/a name\\n' > /etc/next", True, ""),
                ("echo renamed.example > /etc/hostname", True, ""),
                ("echo export PATH=/nowhere > /etc/profile; echo export COLOUR=blue >> /etc/profile", True, ""))
        started("changed settings",
                ("/bin/ls /tmp", True, "(?s)a name.*first|first.*a name"),
                ("/bin/cat /etc/next", False, ""),
                ("echo $COLOUR; pwd", True, "blue"),
                ("uname -n", True, "renamed"),
                ("cat /root/note", True, "kept"),
                ("echo $PATH; ls /sd/test", True, r"(?s)/nowhere.*hello\.txt"),
                ("mylist", False, ""),
                (f"cat {settings}", True, "Board"),
                ("cp /bin/ls /etc/profile; cp /bin/sh /etc/hostname", True, ""))
        started("damaged settings",
                ("ls /sd/test", True, r"hello\.txt"),
                (f"cp /bin/ls {settings}", True, ""),
                ("rm /etc/profile /etc/hostname /etc/passwd", True, ""),
                launcher=True)
        started("missing settings",
                ("cat /etc/hostname /etc/passwd", True, r"espressotang\nroot:"),
                ("echo $PATH; mylist /sd/test", True, r"(?s)/bin:/sd/bin.*hello\.txt"),
                ("rm /root/note /sd/bin/mylist", True, ""))
    except OSError as error:
        results.append(("stopped", False, str(error)[-300:]))
    finally:
        started("put back",
                (f"cp {keep}/hostname /etc/hostname; cp {keep}/profile /etc/profile; cat /etc/profile", True, "PATH"),
                (f"test -e {settings}.kept && mv {settings}.kept {settings}", None, ""),
                (f"rm -r {keep}", True, ""))
    print("\n")
    for what, ok, detail in results:
        print("ok  " if ok else "BAD ", what, "" if ok else detail)
    good = sum(ok for _, ok, _ in results)
    print(f"{good} of {len(results)} passed")
    return good != len(results)


if __name__ == "__main__":
    sys.exit(main())
