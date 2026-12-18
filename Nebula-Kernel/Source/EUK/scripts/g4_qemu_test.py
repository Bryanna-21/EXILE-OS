#!/usr/bin/env python3
"""Explicitly gated runtime status: do not mislabel process-image prep as Ring-3 execution."""
from pathlib import Path
root=Path(__file__).resolve().parents[1]
asm=root/"src/arch/x86_64/exceptions.S"
text=asm.read_text(encoding="utf-8").lower() if asm.exists() else ""
if "swapgs" not in text:
 print("SKIP: Ring-3 exception-entry SWAPGS path is not implemented; no user ELF launch is claimed.")
 raise SystemExit(0)
print("SKIP: no G4 serial-marker user ELF fixture is wired into the boot harness.")
