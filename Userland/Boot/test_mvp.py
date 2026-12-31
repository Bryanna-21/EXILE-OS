#!/usr/bin/env python3
"""Boot native PID 1 twice and verify FAT32 data survives a cold QEMU restart."""
import os
import re
import select
import shutil
import subprocess
import sys
import time


def run_session(image, disk, commands, timeout=75, completion_marker=None):
    qemu = shutil.which("qemu-system-x86_64")
    if not qemu:
        raise SystemExit("qemu-system-x86_64 is required; MVP boot was not tested")
    command = [
        qemu, "-machine", "pc", "-accel", "tcg", "-cpu", "qemu64",
        "-m", "128M", "-boot", "d", "-cdrom", image, "-display", "none",
        "-drive", f"file={disk},format=raw,if=none,id=nebula-rootfs",
        "-device", "ide-hd,drive=nebula-rootfs,bus=ide.0,unit=0",
        "-serial", "stdio", "-monitor", "none", "-no-reboot",
    ]
    proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, bufsize=0)
    transcript = bytearray()
    next_command = 0
    started = False
    deadline = time.monotonic() + timeout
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
                if not started and b"nebula> " in transcript:
                    proc.stdin.write(commands[0][0])
                    proc.stdin.flush()
                    started = True
                if started and next_command < len(commands):
                    expected = commands[next_command][1]
                    if expected in transcript:
                        next_command += 1
                        if next_command == len(commands):
                            if completion_marker is None or completion_marker in transcript:
                                return transcript.decode("utf-8", errors="replace")
                        else:
                            proc.stdin.write(commands[next_command][0])
                            proc.stdin.flush()
            if proc.poll() is not None:
                break
        print(transcript.decode("utf-8", errors="replace"))
        if next_command == 0:
            raise SystemExit("FAIL: native shell prompt did not appear")
        raise SystemExit("FAIL: native shell did not complete the requested command sequence")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def main():
    if len(sys.argv) != 3:
        raise SystemExit("usage: test_mvp.py IMAGE.iso ROOTFS.img")
    image = os.path.abspath(sys.argv[1])
    disk = os.path.abspath(sys.argv[2])
    if not os.path.isfile(image) or os.path.getsize(image) == 0:
        raise SystemExit("MVP ISO is missing or empty")
    if not os.path.isfile(disk) or os.path.getsize(disk) == 0:
        raise SystemExit("FAT32 rootfs disk image is missing or empty")

    initial_commands = [
        (b"help\n", b"Commands: help, version, clear, ls [path], cat <path>, run <module>, exec <path> [args...], service, save TEXT"),
        (b"ls\n", b"etc/\n"),
        (b"ls /etc\n", b"nebula-long-filename-proof.txt\n"),
        (b"ls /var\n", b"nebula.txt\n"),
        (b"cat /etc/fstab\n", b"# Nebula MVP filesystem table."),
        (b"cat /etc/motd\n", b"Welcome to EXILE OS (Nebula)."),
        (b"cat /etc/nebula-long-filename-proof.txt\n", b"Welcome to EXILE OS (Nebula)."),
        (b"run nebula-demo\n", b"process completed"),
        (b"exec /bin/DEMO.ELF hello world\n", b"process completed"),
        (b"exec /bin/OMNI-SERVICE.ELF\n", b"process completed"),
        (b"cat /etc/services/omni-service.conf\n", b"name=omni-service"),
        (b"service\n", b"service manager started at boot"),
        (b"save persistent-across-reboot\n", b"saved to /var/NEBULA.TXT"),
    ]
    payload = "persistent-across-reboot-" + ("multi-cluster-proof-" * 35)
    if len(payload.encode("ascii")) > 4096:
        raise SystemExit("FAIL: persistence fixture exceeds the native write bound")
    initial_commands[-1] = (
        ("save " + payload + "\n").encode("ascii"),
        b"saved to /var/NEBULA.TXT",
    )
    first = run_session(
        image, disk, initial_commands,
        completion_marker=b"OMNI8 SUPERVISOR: background manager reaped PID 2",
    )
    if "NEBULA VFS: mounted FAT32 root at /" not in first:
        raise SystemExit("FAIL: kernel did not mount the FAT32 root through the VFS")
    if first.count("Nebula demo child: hello from a separate process") < 2:
        raise SystemExit("FAIL: native child did not execute its user-space payload")
    spawned_processes = re.findall(r"OMNI8 PROCESS: spawned PID \\d+ in address space \\d+", first)
    if len(spawned_processes) < 10:
        raise SystemExit("FAIL: manager, shell applications, and managed services did not all spawn")
    successful_child_exits = re.findall(r"OMNI8 PROCESS: child PID \\d+ exited with status 7", first)
    if len(successful_child_exits) != 2:
        raise SystemExit("FAIL: native shell did not wait for both application children and observe status 7")
    if "process completed" not in first:
        raise SystemExit("FAIL: shell did not report the child exit status")
    if "Nebula argv/envp validated" not in first:
        raise SystemExit("FAIL: filesystem-launched application did not receive its argv and environment")
    if "OMNI8 SUPERVISOR: background manager started PID 2" not in first:
        raise SystemExit("FAIL: PID 1 did not launch the background service manager during boot")
    if "background service manager launched" not in first:
        raise SystemExit("FAIL: PID 1 did not confirm automatic service-manager startup")
    if "OMNI8 SUPERVISOR: discovered 2 service manifests" not in first:
        raise SystemExit("FAIL: PID 1 did not discover both filesystem service manifests")
    if first.count("Nebula service: filesystem manifest launch and heartbeat ok") != 6:
        raise SystemExit("FAIL: both services did not heartbeat across their bounded restart cycles")
    if first.count("OMNI8 SUPERVISOR: started omni-service PID") != 3:
        raise SystemExit("FAIL: primary service did not complete its initial launch and two restarts")
    if first.count("OMNI8 SUPERVISOR: started telemetry PID") != 3:
        raise SystemExit("FAIL: dependent service did not start after its dependency became healthy")
    if first.count("OMNI8 SUPERVISOR: omni-service PID") != 3:
        raise SystemExit("FAIL: primary service exits were not reconciled and reaped")
    if first.count("OMNI8 SUPERVISOR: telemetry PID") != 3:
        raise SystemExit("FAIL: dependent service exits were not reconciled and reaped")
    if "one or more services exhausted policy" not in first:
        raise SystemExit("FAIL: multi-service restart budgets were not enforced")
    if "OMNI8 SUPERVISOR: background manager reaped PID 2" not in first:
        raise SystemExit("FAIL: PID 1 did not reclaim the completed manager process")
    if "saved to /var/NEBULA.TXT" not in first:
        raise SystemExit("FAIL: native shell did not confirm the rootfs write")
    second = run_session(
        image, disk,
        [(b"cat /var/NEBULA.TXT\n", payload.encode("ascii"))],
    )
    if payload not in second:
        raise SystemExit("FAIL: multi-cluster file contents did not survive a cold QEMU restart")
    print(first)
    print(second)
    print("PASS: FAT32 file contents survived a cold QEMU restart.")


if __name__ == "__main__":
    raise SystemExit(main())
