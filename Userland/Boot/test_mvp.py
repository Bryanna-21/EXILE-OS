#!/usr/bin/env python3
"""Boot the native-userland ISO and exercise the serial shell through QEMU."""
import os
import select
import shutil
import subprocess
import sys
import time

def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: test_mvp.py IMAGE.iso")
    qemu = shutil.which("qemu-system-x86_64")
    if not qemu:
        raise SystemExit("qemu-system-x86_64 is required; MVP boot was not tested")
    image = os.path.abspath(sys.argv[1])
    if not os.path.isfile(image) or os.path.getsize(image) == 0:
        raise SystemExit("MVP ISO is missing or empty")
    command = [
        qemu, "-machine", "pc", "-accel", "tcg", "-cpu", "qemu64",
        "-m", "128M", "-boot", "d", "-cdrom", image, "-display", "none",
        "-serial", "stdio", "-monitor", "none", "-no-reboot",
    ]
    proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, bufsize=0)
    transcript = bytearray()
    sent = False
    deadline = time.monotonic() + 75
    try:
        while time.monotonic() < deadline:
            ready, _, _ = select.select([proc.stdout], [], [], 0.25)
            if ready:
                chunk = os.read(proc.stdout.fileno(), 4096)
                if not chunk:
                    break
                transcript.extend(chunk)
                if b"OMNI8 FAIL:" in transcript or b"NEBULA FAIL:" in transcript:
                    print(transcript.decode("utf-8", errors="replace"))
                    raise SystemExit("FAIL: kernel reported a boot/runtime error")
                if not sent and b"nebula> " in transcript:
                    proc.stdin.write(b"help\n")
                    proc.stdin.flush()
                    sent = True
                if sent and b"Commands: help, version, clear" in transcript:
                    print(transcript.decode("utf-8", errors="replace"))
                    print("PASS: native PID 1 launched the shell; help command responded.")
                    return 0
            if proc.poll() is not None:
                break
        print(transcript.decode("utf-8", errors="replace"))
        if not sent:
            raise SystemExit("FAIL: native shell prompt did not appear")
        raise SystemExit("FAIL: shell did not answer help/version before timeout")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()

if __name__ == "__main__":
    raise SystemExit(main())
