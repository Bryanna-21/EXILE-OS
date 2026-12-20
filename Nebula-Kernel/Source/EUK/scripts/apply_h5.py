#!/usr/bin/env python3
"""Idempotently apply the two opt-in H5 kernel/build registration edits."""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
kernel = ROOT / "src" / "kernel.rs"
build = ROOT / "scripts" / "build.py"

def replace_once(path: Path, old: str, new: str) -> None:
    text = path.read_text(encoding="utf-8")
    if new in text:
        return
    if text.count(old) != 1:
        raise SystemExit(f"expected one integration anchor in {path.relative_to(REPO)}")
    path.write_text(text.replace(old, new), encoding="utf-8")

replace_once(
    kernel,
    '#[cfg(euk_h4)]\n#[allow(dead_code)]\nmod h4;\n',
    '#[cfg(euk_h4)]\n#[allow(dead_code)]\nmod h4;\n'
    '// H5 pressure coordination is opt-in and explicitly driven; never boot-invoked.\n'
    '#[cfg(euk_h5)]\n#[allow(dead_code)]\nmod h5;\n',
)
replace_once(
    build,
    "p.add_argument('--h4', action='store_true', help='compile the opt-in H4 ownership-safe teardown integration (cfg euk_h4); never activates teardown at boot')\n",
    "p.add_argument('--h4', action='store_true', help='compile the opt-in H4 ownership-safe teardown integration (cfg euk_h4); never activates teardown at boot')\n"
    "p.add_argument('--h5', action='store_true', help='compile the opt-in H5 bounded pressure coordinator (cfg euk_h5); no worker is scheduled at boot')\n",
)
needle = "(['--cfg','euk_d6'] if a.d6 else [])"
replacement = needle + " + (['--cfg','euk_h5'] if a.h5 else [])"
text = build.read_text(encoding="utf-8")
if replacement not in text:
    if text.count(needle) != 1:
        raise SystemExit("could not find unique build cfg integration anchor")
    build.write_text(text.replace(needle, replacement), encoding="utf-8")
print("H5 opt-in kernel/build integration applied; default boot path unchanged.")
