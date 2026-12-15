#!/usr/bin/env python3
"""K7 regression tests for fail-closed evidence classification."""
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("audit_k7.py")
SPEC = importlib.util.spec_from_file_location("audit_k7", SCRIPT)
audit_k7 = importlib.util.module_from_spec(SPEC)
assert SPEC and SPEC.loader
SPEC.loader.exec_module(audit_k7)


class K7EvidenceTests(unittest.TestCase):
    def test_missing_evidence_is_not_a_pass(self):
        blockers = audit_k7.evidence_blockers({})
        self.assertEqual(len(blockers), len(audit_k7.EVIDENCE_CATEGORIES))

    def test_pass_requires_concrete_artifact_reference(self):
        evidence = {
            name: {"status": "passed", "artifact": "EVIDENCE/" + name + ".txt"}
            for name in audit_k7.EVIDENCE_CATEGORIES
        }
        self.assertEqual(audit_k7.evidence_blockers(evidence), [])
        evidence["physical_hardware"]["artifact"] = ""
        self.assertTrue(any("physical_hardware" in x
                            for x in audit_k7.evidence_blockers(evidence)))

    def test_pending_or_unknown_status_never_passes(self):
        evidence = {
            name: {"status": "passed", "artifact": "EVIDENCE/" + name + ".txt"}
            for name in audit_k7.EVIDENCE_CATEGORIES
        }
        evidence["qemu_pc"]["status"] = "pending"
        evidence["qemu_q35"]["status"] = "simulated"
        blockers = audit_k7.evidence_blockers(evidence)
        self.assertTrue(any("qemu_pc" in x for x in blockers))
        self.assertTrue(any("qemu_q35" in x for x in blockers))

    def test_current_main_predecessors_remain_blocked(self):
        blockers, manifests = audit_k7.audit()
        self.assertTrue(blockers)
        self.assertFalse(manifests["K6"].get("activation_authorized", False))
        self.assertFalse(manifests["K5"].get("release_authorized", False))

    def test_zero_evidence_cannot_authorize_release(self):
        evidence = {
            name: {"status": "pending", "artifact": None}
            for name in audit_k7.EVIDENCE_CATEGORIES
        }
        self.assertEqual(len(audit_k7.evidence_blockers(evidence)),
                         len(audit_k7.EVIDENCE_CATEGORIES))


if __name__ == "__main__":
    unittest.main(verbosity=2)
