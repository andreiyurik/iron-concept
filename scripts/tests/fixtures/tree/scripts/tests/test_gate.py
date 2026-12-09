import unittest


class TestGate(unittest.TestCase):
    def test_req_ccc_001_the_gate_exists(self):
        self.assertTrue(True)

    @unittest.skip("not yet")
    def test_req_ccc_003_a_skipped_gate_test(self):
        self.assertTrue(True)

    def test_req_aaa_002_a_script_test_naming_a_unit_requirement(self):
        self.assertTrue(True)
