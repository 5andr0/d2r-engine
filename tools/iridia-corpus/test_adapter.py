"""Boundary-stop and immutable-resume controls, with no shader conversion."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

class Adapter(unittest.TestCase):
    def test_boundary_stop_and_identity_mismatch_fail_closed(self):
        with tempfile.TemporaryDirectory()as temp:
            root=Path(temp);out=root/'run';out.mkdir()
            cases=root/'cases.json';cases.write_text(json.dumps(dict(cases=[dict(sha256='original-test-program')])))
            (out/'STOP_REQUESTED.json').write_text(json.dumps(dict(reason='control')))
            command=[sys.executable,str(Path(__file__).with_name('run_adapter_cases.py')),
                     '--cases',str(cases),'--probe',sys.executable,'--output',str(out),'--timeout','2']
            result=subprocess.run(command,capture_output=True,timeout=5)
            self.assertEqual(result.returncode,0,result.stderr)
            checkpoint=json.loads((out/'STOP_CHECKPOINT.json').read_text())
            self.assertFalse(checkpoint['complete']);self.assertEqual(checkpoint['terminal'],0)
            self.assertFalse((out/'cases').exists());self.assertFalse((out/'WRITER_LOCK.json').exists())
            identity=(out/'IDENTITY.json').read_bytes()
            changed=command[:-1]+['3']
            result=subprocess.run(changed,capture_output=True,timeout=5)
            self.assertNotEqual(result.returncode,0)
            self.assertIn(b'Resume identity mismatch',result.stderr)
            self.assertEqual((out/'IDENTITY.json').read_bytes(),identity)
            self.assertFalse((out/'WRITER_LOCK.json').exists())

if __name__=='__main__':unittest.main()
