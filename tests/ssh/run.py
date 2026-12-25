#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Test the board's SSH code on the PC, with OpenSSH's client and a hostile one.

    tests/ssh/run.py
    tests/ssh/run.py --mutants   show that planted bugs are caught

Uses keys and files of its own, and none of the user's.
"""
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
LIB, CIPHER, KEYS, WIRE = (f"userland/ssh/src/{n}.rs" for n in ("lib", "cipher", "keys", "wire"))
MUTANTS = [
    (LIB, "self.session.is_none() && !agreed(lists[0], &[STRICT_CLIENT])", "false"),
    (LIB, "_ if self.stage == Stage::Start => return Err(OUT_OF_PLACE),", "_ if self.stage == Stage::Start && payload[0] > DEBUG => return Err(OUT_OF_PLACE),"),
    (LIB, "            DISCONNECT..=DEBUG => return Ok(()),\n            // Theirs", "            // Theirs"),
    (LIB, "Change::Agreed(..) | Change::Ours(_)) => return", "Change::Ours(_)) => return"),
    (LIB, "Change::Agreed(..) | Change::Ours(_)) => return", "Change::Agreed(..)) => return"),
    (LIB, "Change::None if self.stage == Stage::Open =>", "Change::None =>"),
    (LIB, "if shared == [0; 32] {", "if false {"),
    (LIB, "                if payload[0] == NEWKEYS {\n                    self.received = 0;\n                }\n", ""),
    (LIB, "        self.sent = 0;\n        self.bytes = 0;", "        self.bytes = 0;"),
    (LIB, "authorized.contains(key)", "true"),
    (LIB, "user == USER && ", ""),
    (LIB, ' && service == b"ssh-connection"', ""),
    (LIB, "keys::signed(&key, &data.0, signature).is_some()", "true"),
    (LIB, "string(&session).byte(AUTH_REQUEST)", "string(&[5; 32]).byte(AUTH_REQUEST)"),
    (LIB, "self.tries >= TRIES", "self.tries > TRIES"),
    (LIB, "self.requests >= REQUESTS", "false"),
    (LIB, "self.stage != Stage::Open && now", "self.stage == Stage::Start && now"),
    (LIB, "(Stage::Open, CHANNEL_OPEN)", "(_, CHANNEL_OPEN)"),
    (LIB, " || self.channel.is_some() {", " {"),
    (LIB, "c.ours.checked_sub(n).ok_or((PROTOCOL, \"more than the window holds\"))?", "c.ours.saturating_sub(n)"),
    (LIB, "if self.changing() && payload[0] >= AUTH_REQUEST {", "if false {"),
    (LIB, "!self.changing() && self.output", "self.output"),
    (LIB, "(c.window.min(c.packet) as usize)", "(c.packet as usize)"),
    (LIB, "*self.session.get_or_insert(hash)", "*self.session.insert(hash)"),
    (LIB, "self.bytes >= self.renew_bytes || ", ""),
    (LIB, " || now - self.renewed_at >= RENEW_MS", ""),
    (LIB, "(8..=PACKET_MOST)", "(8..=usize::MAX)"),
    (LIB, "padding < 4 || 5 + 1 + padding > 4 + length", "padding < 4"),
    (LIB, "let wrong = guess && ", "let wrong = false && "),
    (LIB, "let wrong = guess && ", "let wrong = "),
    (LIB, "if c.taken >= WINDOW / 4 {", "if false {"),
    (LIB, "r.number() != Some(0) || ", "r.number().is_none() || "),
    (CIPHER, "if !bool::from(tag.compute_unpadded(&packet[..end]).as_slice().ct_eq(&packet[end..])) {", "if false {"),
    (CIPHER, "stream(&self.length, count).apply_keystream(&mut packet[..4]);",
     "stream(&self.main, count).apply_keystream(&mut packet[..4]);"),
    (KEYS, "let ours = words.next().is_some_and(|word| word.as_bytes() == KIND);",
     "let ours = words.any(|word| word.as_bytes() == KIND);"),
    (KEYS, "if part.len() != 4 {", "if false {"),
    (WIRE, "b >= 0x80", "b > 0x80"),
]


class Failed(Exception):
    pass


def expect(what, good, detail=""):
    if not good:
        raise Failed(f"{what} {detail}")
    expect.count += 1


expect.count = 0


def build(root):
    host = re.search(r"^host: (.+)$", subprocess.check_output(["rustc", "-vV"], text=True), re.M)[1]
    target = f"{root}/tests/ssh/target"
    subprocess.run(["cargo", "build", "--release", "--locked", "--quiet", "--target", host, "--target-dir", target],
                   check=True, cwd=f"{root}/tests/ssh")
    return f"{target}/{host}/release/ssh-test"


class Server:
    def __init__(self, tool, work, name, renew=1 << 30):
        self.process = subprocess.Popen([tool, "serve", f"{work}/{name}.pub", str(renew)], text=True,
                                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        port, self.fingerprint, keys, others = self.process.stdout.readline().split()
        self.port = int(port)
        expect("the file's key", (keys, others) == ("1", "0"))

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.kill()
        self.process.wait()


def damaging(port, after):
    """A way to `port` that changes a bit of what the client sends, there."""
    listener = socket.create_server(("127.0.0.1", 0))

    def copy(a, b, at):
        seen = 0
        try:
            while data := bytearray(a.recv(4096)):
                if at is not None and seen <= at < seen + len(data):
                    data[at - seen] ^= 1
                seen += len(data)
                b.sendall(data)
        except OSError:
            pass
        for s in (a, b):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def run():
        a = listener.accept()[0]
        b = socket.create_connection(("127.0.0.1", port))
        threading.Thread(target=copy, args=(a, b, after), daemon=True).start()
        copy(b, a, None)

    threading.Thread(target=run, daemon=True).start()
    return listener.getsockname()[1]


def openssh(tool):
    with tempfile.TemporaryDirectory() as work:
        for name in ("mine", "other"):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", f"{work}/{name}"], check=True)

        def ssh(port, *options, key="mine", typed="", command=(), user="root"):
            p = subprocess.run(
                ["ssh", "-F", "none", "-tt", "-p", str(port), "-i", f"{work}/{key}", "-o", "IdentitiesOnly=yes",
                 "-o", "IdentityAgent=none", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new",
                 "-o", f"UserKnownHostsFile={work}/known", "-o", "GlobalKnownHostsFile=none", *options,
                 f"{user}@127.0.0.1", *command],
                input=typed.encode(), capture_output=True, timeout=30)
            return p.returncode, p.stdout.decode(), p.stderr.decode()

        with Server(tool, work, "mine") as server:
            code, out, said = ssh(server.port, "-vvv", typed="hello\nexit\n")
            expect("a session", code == 0 and out == "got hello\r\n", (code, out, said[-600:]))
            expect("its host key", server.fingerprint in said, server.fingerprint)
            expect("strict exchange", "will use strict KEX ordering" in said, said[-3000:])
            code, out, said = ssh(server.port, "-o", "HostKeyAlgorithms=ssh-ed25519", key="other", typed="exit\n")
            expect("another key", code == 255 and "Permission denied (publickey)" in said and not out, said)
            code, out, said = ssh(server.port, user="vash", typed="exit\n")
            expect("another user", code == 255 and "Permission denied (publickey)" in said and not out, said)
            code, out, said = ssh(server.port, "-o", "PreferredAuthentications=password,keyboard-interactive")
            expect("no password is asked for", code == 255 and "Permission denied (publickey)" in said, said)
            code, out, said = ssh(server.port, command=["ls"])
            expect("no single commands", code != 0 and not out, (code, out, said))
            said = subprocess.run(["ssh-keyscan", "-p", str(server.port), "-t", "ed25519", "127.0.0.1"], text=True,
                                  capture_output=True, timeout=20).stdout
            # It does not offer the strict exchange.
            expect("no key scan", "ssh-ed25519" not in said, said)
            for after in (30, 1700, 2200, 2500):
                code, out, said = ssh(damaging(server.port, after), "-o", "StrictHostKeyChecking=no",
                                      typed="hello\n" * 2000 + "exit\n")
                expect(f"a changed bit at {after}", code == 255, (code, said[-300:]))
            code, out, said = ssh(server.port, typed="".join(f"line {i}\n" for i in range(9000)) + "exit\n")
            expect("much typed", code == 0 and out == "".join(f"got line {i}\r\n" for i in range(9000)), (code, len(out)))
        lines = "".join(f"line {i}\r\n" for i in range(200_000))
        for renew, limit in ((1 << 30, "default"), (100_000, "default"), (1 << 30, "64K"), (70_000, "90K")):
            with Server(tool, work, "mine", renew) as server:
                code, out, said = ssh(server.port, "-v", "-o", f"RekeyLimit={limit}", "-o", "StrictHostKeyChecking=no",
                                      "-o", "UserKnownHostsFile=/dev/null", typed="flood 200000\nexit\n")
                changes = said.count("SSH2_MSG_NEWKEYS received")
                expect("two megabytes", code == 0 and out == lines, (code, len(out), said[-300:]))
                # Fewer than the bytes would give: a renewal begins only when the last is over.
                expect(f"new keys at {renew} and {limit}", changes >= 5 if limit != "default" or renew < 1 << 30
                       else changes == 1, changes)


def main():
    if "--one" in sys.argv:
        try:
            tool = build(sys.argv[2])
            p = subprocess.run([tool, "attack", sys.argv[3]], text=True, capture_output=True, timeout=120)
            print((p.stdout + p.stderr).strip())
            if p.returncode:
                raise Failed((p.stdout + p.stderr).strip().splitlines()[0])
            openssh(tool)
        except (Failed, subprocess.TimeoutExpired) as error:
            print(f"FAIL: {str(error)[:3000]}")
            return 1
        print(f"{expect.count} checks passed with OpenSSH's client")
        return 0
    bad = subprocess.run([sys.executable, __file__, "--one", ROOT, "2000"]).returncode
    if "--mutants" in sys.argv:
        waiting = list(MUTANTS)
        running = []
        while waiting or running:
            while waiting and len(running) < max(1, (os.cpu_count() or 2) // 2):
                name, old, new = waiting.pop(0)
                work = tempfile.mkdtemp()
                for part in ("userland/ssh", "tests/ssh"):
                    shutil.copytree(f"{ROOT}/{part}", f"{work}/{part}", ignore=shutil.ignore_patterns("target"))
                text = open(f"{work}/{name}").read()
                assert text.count(old) == 1, (text.count(old), old)
                open(f"{work}/{name}", "w").write(text.replace(old, new))
                running.append((old, new, work, subprocess.Popen(
                    [sys.executable, __file__, "--one", work, "100"], text=True,
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT)))
            old, new, work, process = running.pop(0)
            said = process.communicate(timeout=300)[0].strip().splitlines()
            why = next((line for line in said if line.startswith("FAIL")), None)
            print(f"{'caught' if why else 'MISSED'}: {old.strip()[:70]} -> {new.strip()[:30]}  ({(why or said[-1])[:70]})")
            bad += why is None
            shutil.rmtree(work)
    return bad != 0


if __name__ == "__main__":
    sys.exit(main())
