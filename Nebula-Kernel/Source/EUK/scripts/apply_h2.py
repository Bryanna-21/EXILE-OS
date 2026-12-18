#!/usr/bin/env python3
"""Transactional, idempotent H2 integration patcher."""
from pathlib import Path
import os
import stat
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def transform(data: str, old: str, new: str, path: Path) -> str:
    old_count = data.count(old)
    new_count = data.count(new)

    # The replacement contains the original anchor. Recognise that state.
    if new_count == 1:
        if old_count == 1:
            return data
        raise RuntimeError(f"Ambiguous applied patch in {path}: old={old_count}")

    if new_count > 1:
        raise RuntimeError(f"Ambiguous applied patch in {path}: {new_count}")

    if old_count != 1:
        raise RuntimeError(
            f"Expected one original anchor in {path}, found {old_count}"
        )

    return data.replace(old, new, 1)


def stage(path: Path, content: bytes, mode: int) -> Path:
    fd, name = tempfile.mkstemp(prefix=".h2-stage-", dir=str(path.parent))
    temp = Path(name)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(content)
        os.chmod(temp, stat.S_IMODE(mode))
        return temp
    except BaseException:
        temp.unlink(missing_ok=True)
        raise


def main() -> None:
    kernel = ROOT / "src" / "kernel.rs"
    vm_mod = ROOT / "src" / "e3" / "vm" / "mod.rs"

    targets = {
        kernel: [
            (
                "#[allow(dead_code)]\nmod frame_alloc;\n",
                "#[allow(dead_code)]\nmod frame_alloc;\n"
                "#[allow(dead_code)]\nmod h2;\n",
            ),
            (
                '    if frames.check_invariants().is_err() {\n'
                '        fail("physical frame allocator audit");\n'
                "    }\n",
                '    if frames.check_invariants().is_err() {\n'
                '        fail("physical frame allocator audit");\n'
                "    }\n"
                "    if h2::lifecycle::boot_self_check(frames).is_err() {\n"
                '        fail("H2 ownership self-check");\n'
                "    }\n",
            ),
        ],
        vm_mod: [
            (
                "pub mod frame_source;\n",
                "pub mod frame_source;\npub mod h2_provider;\n",
            ),
        ],
    }

    originals = {}
    updated = {}
    modes = {}

    # Preflight every target and every anchor before writing anything.
    for path, edits in targets.items():
        if not path.is_file():
            raise RuntimeError(f"Missing integration target: {path}")

        raw = path.read_bytes()
        text = raw.decode("utf-8")
        newline = "\r\n" if b"\r\n" in raw else "\n"

        originals[path] = raw
        modes[path] = path.stat().st_mode

        for old, new in edits:
            old = old.replace("\n", newline)
            new = new.replace("\n", newline)
            text = transform(text, old, new, path)

        updated[path] = text.encode("utf-8")

    staged = {}
    replaced = []

    try:
        for path in targets:
            if updated[path] != originals[path]:
                staged[path] = stage(path, updated[path], modes[path])

        for path, temp in staged.items():
            os.replace(temp, path)
            replaced.append(path)

    except BaseException:
        for path in reversed(replaced):
            restore = stage(path, originals[path], modes[path])
            os.replace(restore, path)
        raise

    finally:
        for temp in staged.values():
            temp.unlink(missing_ok=True)

    print("H2 integration edits applied safely (or already present).")


if __name__ == "__main__":
    main()
