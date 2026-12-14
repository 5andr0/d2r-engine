"""Failure containment controls for the external diagnostic orchestrator."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from run_batches import child,summarize
import time

class Batches(unittest.TestCase):
    def test_hung_child_is_terminated_and_captured(self):
        with tempfile.TemporaryDirectory()as d:
            r=Path(d)
            ready = r / 'ready'
            command = [sys.executable, '-I', '-S', '-c',
                       'import sys, time; print("started", flush=True); '
                       'open(sys.argv[1], "x").close(); time.sleep(10)', str(ready)]

            # Give this fixture time to boot before the real 200 ms wait.
            # Signal separately so the stdout check still tests capture.
            spawn = subprocess.Popen
            process = None

            def start_ready(*args, **kwargs):
                nonlocal process
                process = spawn(*args, **kwargs)
                deadline = time.monotonic() + 2
                while not ready.exists():
                    if process.poll() is not None:
                        self.fail(f'child exited before readiness: {process.returncode}')
                    if time.monotonic() >= deadline:
                        self.fail('child did not signal readiness')
                    time.sleep(0.01)
                return process

            try:
                with patch.object(subprocess, 'Popen', start_ready):
                    result = child(command, r / 'out', r / 'err', 0.2)
                self.assertTrue(result['timed_out'])
                self.assertLess(result['seconds'], 3)
                self.assertIsNotNone(process.returncode)
                self.assertEqual(result['exit'], process.returncode)
                self.assertNotEqual(result['exit'], 0)
                self.assertEqual((r / 'out').read_text().splitlines(), ['started'])
                self.assertEqual((r / 'err').read_bytes(), b'')
            finally:
                if process is not None and process.poll() is None:
                    process.kill()
                    process.wait()

    def test_unreached_record_does_not_claim_complete_conversion(self):
        report=summarize({'x':dict(status='CHILD_TIMEOUT_NO_RESULT',probe_row=None)},1,time.monotonic())
        self.assertFalse(report['complete'])
        self.assertEqual(report['probe_cases_reached'],0)
        self.assertEqual(report['readiness'],'DIAGNOSTIC_ONLY_NOT_READY')

if __name__=='__main__':unittest.main()
