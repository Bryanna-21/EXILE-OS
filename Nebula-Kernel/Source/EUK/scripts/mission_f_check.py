#!/usr/bin/env python3
"""Static Mission F (F1-F5) source checks. Not a compiler and not a hardware validator.

Checks, over every Mission F source file (src/e3, src/e4, src/h2, src/vm_selftest.rs):
  1. module wiring: every .rs file is reachable through `mod` declarations from its
     crate root, and every declaration resolves to a file (no orphans, no dangling mods);
  2. the file inventory in scripts/mission_f_manifest.json equals the files on disk;
  3. no CR3 write / invlpg / MSR / descriptor-table instruction and no inline assembly
     outside the allow-listed E3 hardware primitives (e3/vm/x86_64.rs, pre-existing);
     reading CR3 is allowed only in the kernel self-test hook;
  4. every `unsafe` block, fn and impl carries a safety justification.
"""
import json
import re
import sys
from pathlib import Path

KERNEL = Path(__file__).resolve().parents[1]
SRC = KERNEL / "src"
ROOTS = [SRC / "e3" / "mod.rs", SRC / "e4" / "mod.rs", SRC / "h2" / "mod.rs", SRC / "vm_selftest.rs"]
DIRS = [SRC / "e3", SRC / "e4", SRC / "h2"]
HARDWARE_PRIMITIVES = {SRC / "e3" / "vm" / "x86_64.rs"}
KERNEL_HOOK = SRC / "vm_selftest.rs"
MANIFEST = Path(__file__).resolve().with_name("mission_f_manifest.json")
MOD_RE = re.compile(r"^\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;", re.M)
PATH_MOD_RE = re.compile(r'^\s*(?:#\[[^\]]*\]\s*)*#\[path\s*=\s*"([^"]+)"\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;', re.M)


def strip_comments(text: str) -> str:
    """Remove Rust comments without treating // inside quoted paths or strings as comments."""
    out = []
    i = 0
    in_string = False
    escaped = False
    line_comment = False
    block_depth = 0
    while i < len(text):
        ch = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if line_comment:
            if ch == "\n":
                out.append(ch)
                line_comment = False
            else:
                out.append(" ")
        elif block_depth:
            if ch == "/" and nxt == "*":
                block_depth += 1
                out.extend((" ", " "))
                i += 1
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                out.extend((" ", " "))
                i += 1
            else:
                out.append("\n" if ch == "\n" else " ")
        elif in_string:
            out.append(ch)
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
            out.append(ch)
        elif ch == "/" and nxt == "/":
            line_comment = True
            out.append(" ")
            i += 1
        elif ch == "/" and nxt == "*":
            block_depth = 1
            out.append(" ")
            i += 1
        else:
            out.append(ch)
        i += 1
    return "".join(out)

def children(path: Path):
    """Files declared by `mod name;` inside `path`."""
    if path == KERNEL_HOOK:
        return []  # declared by kernel.rs; has no children
    base = path.parent if path.name == "mod.rs" else path.parent / path.stem
    out = []
    source = strip_comments(path.read_text(encoding="utf-8"))
    explicit_modules = set()
    for relative, name in PATH_MOD_RE.findall(source):
        target = (path.parent / relative).resolve()
        if not target.is_file():
            raise SystemExit(
                f"missing #[path] module {relative!r} for {path.relative_to(KERNEL)}"
            )
        out.append(target)
        explicit_modules.add(name)
    for name in MOD_RE.findall(source):
        if name in explicit_modules:
            continue
        flat, nested = base / f"{name}.rs", base / name / "mod.rs"
        if flat.is_file():
            out.append(flat)
        elif nested.is_file():
            out.append(nested)
        else:
            raise SystemExit(f"dangling module {name!r} in {path.relative_to(KERNEL)}")
    return out


def reachable():
    seen, stack = set(), list(ROOTS)
    while stack:
        p = stack.pop()
        if p in seen:
            continue
        if not p.is_file():
            raise SystemExit(f"missing Mission F root {p.relative_to(KERNEL)}")
        seen.add(p)
        stack.extend(children(p))
    return seen


def main() -> int:
    wired = reachable()
    on_disk = {p for d in DIRS for p in d.rglob("*.rs")} | {KERNEL_HOOK}
    orphans = sorted(str(p.relative_to(KERNEL)) for p in on_disk - wired)
    if orphans:
        raise SystemExit("orphan Rust files not reachable from any `mod` declaration:\n  " + "\n  ".join(orphans))

    # Inventory: the manifest must list exactly the Mission F files on disk, so a new,
    # renamed or deleted Mission F file cannot go unnoticed.
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    actual = {str(p.relative_to(KERNEL)) for p in on_disk}
    actual |= {str(p.relative_to(KERNEL)) for d in DIRS for p in d.rglob("*.md")}
    actual |= {f"docs/{p.name}" for p in (KERNEL / "docs").glob("MISSION_F*.md")}
    scripts = sorted(f"scripts/{p.name}" for p in (KERNEL / "scripts").glob("*")
                     if re.fullmatch(r"(mission_f_check|test_f\d?\w*|test_mission_f)\.py", p.name))
    if "--update-manifest" in sys.argv:
        manifest["files"] = sorted(actual)
        manifest["scripts"] = scripts
        MANIFEST.write_text(json.dumps(manifest, indent=1) + "\n", encoding="utf-8")
        print("manifest updated:", len(actual), "files,", len(scripts), "scripts")
        return 0
    listed = set(manifest["files"]) | set(manifest["scripts"])
    expected = actual | set(scripts)
    if listed != expected:
        raise SystemExit(
            "scripts/mission_f_manifest.json is out of date (run with --update-manifest):\n"
            + "".join(f"  unlisted: {f}\n" for f in sorted(expected - listed))
            + "".join(f"  stale:    {f}\n" for f in sorted(listed - expected))
        )

    # CR3 / flush / assembly policy.
    forbidden = [
        r"mov\s+cr3", r"write_cr3", r"\binvlpg\b", r"\binvpcid\b", r"\bwrmsr\b",
        r"\blgdt\b", r"\blidt\b", r"cr3\s*,", r"\basm!", r"\bglobal_asm!",
    ]
    for path in sorted(wired):
        if path in HARDWARE_PRIMITIVES:
            continue
        code = strip_comments(path.read_text(encoding="utf-8")).lower()
        for pattern in forbidden:
            if re.search(pattern, code):
                if path == KERNEL_HOOK and pattern in (r"\basm!",) and "mov {}, cr3" in code:
                    continue  # the hook only *reads* CR3 to prove the root did not change
                raise SystemExit(f"forbidden activation/flush/asm token /{pattern}/ in {path.relative_to(KERNEL)}")

    # Safety justification for every unsafe construct.
    problems = []
    for path in sorted(wired):
        lines = path.read_text(encoding="utf-8").splitlines()
        for i, line in enumerate(lines):
            code = line.split("//")[0]
            if not re.search(r"\bunsafe\b", code):
                continue
            window = "\n".join(lines[max(0, i - 8): i + 1])
            if re.search(r"\bunsafe\s+(fn|impl|trait)\b", code) or re.search(r"\bpub\s+(const\s+)?unsafe\b", code):
                ok = "# Safety" in "\n".join(lines[max(0, i - 14): i + 1]) or "SAFETY" in window
            else:
                ok = "SAFETY" in window or "Safety" in window
            if not ok:
                problems.append(f"{path.relative_to(KERNEL)}:{i + 1}: unsafe without a safety justification")
    if problems:
        raise SystemExit("\n".join(problems))
    print(f"Mission F static check: {len(wired)} Rust files wired, inventory matches manifest, "
          "no activation/flush/asm tokens outside e3/vm/x86_64.rs, every unsafe is justified")
    print("This check does not establish Rust compilation or hardware correctness.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
