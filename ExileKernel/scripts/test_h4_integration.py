#!/usr/bin/env python3
"""Run the H4 production integration harness, including E3 source consumption and H3."""
from pathlib import Path
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
subprocess.run([sys.executable, root / "scripts" / "test_h4.py"], check=True)
