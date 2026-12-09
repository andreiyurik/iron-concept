import os
import unittest

import requirements
import traceability
from traceability import EXEMPT, IMPLEMENTED, PENDING, UNTESTED, Requirement

PREFIXES = {"AAA", "BBB", "CCC", "ALM", "NTF", "API", "SEC", "ENG"}
TREE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures", "tree")


def fixture_requirements():
    defined = [Requirement(f"REQ-AAA-{n:03d}", "unit", "") for n in range(1, 14)]
    defined += [Requirement(f"REQ-BBB-{n:03d}", "integration", "") for n in range(1, 16)]
    defined += [Requirement("REQ-CCC-001", "ci", ""), Requirement("REQ-CCC-002", "review", "")]
    defined += [Requirement("REQ-CCC-003", "ci", "")]
    markers = {rid: PENDING for rid in PENDING_IN_FIXTURE}
    markers.update({"REQ-AAA-008": UNTESTED, "REQ-AAA-009": UNTESTED})
    return [Requirement(r.rid, r.level, markers.get(r.rid, "")) for r in defined]


PENDING_IN_FIXTURE = {
    "REQ-AAA-006",
    "REQ-AAA-007",
    "REQ-AAA-010",
    "REQ-AAA-011",
    "REQ-AAA-013",
    "REQ-BBB-007",
    "REQ-BBB-008",
    "REQ-BBB-009",
    "REQ-BBB-010",
    "REQ-BBB-012",
    "REQ-BBB-014",
    "REQ-BBB-015",
    "REQ-CCC-003",
}


class TestNames(unittest.TestCase):
    def test_a_range_names_every_id_in_it(self):
        ids, problem = traceability.parse_test_name("req_alm_005_to_008_alarm_detection", PREFIXES)
        self.assertEqual(problem, "")
        self.assertEqual(ids, ["REQ-ALM-005", "REQ-ALM-006", "REQ-ALM-007", "REQ-ALM-008"])

    def test_several_ids_share_the_prefix_before_them(self):
        ids, _ = traceability.parse_test_name("req_ntf_014_017_quiet_hours", PREFIXES)
        self.assertEqual(ids, ["REQ-NTF-014", "REQ-NTF-017"])

    def test_a_mixed_name_switches_prefix_with_or_without_req(self):
        ids, _ = traceability.parse_test_name("req_alm_002_011_016_to_018_eng_007_req_sec_003_vectors", PREFIXES)
        self.assertEqual(
            ids,
            ["REQ-ALM-002", "REQ-ALM-011", "REQ-ALM-016", "REQ-ALM-017", "REQ-ALM-018", "REQ-ENG-007", "REQ-SEC-003"],
        )

    def test_the_description_ends_the_ids(self):
        ids, _ = traceability.parse_test_name("req_api_013_to_the_limit_042", PREFIXES)
        self.assertEqual(ids, ["REQ-API-013"])

    def test_malformed_names_are_problems(self):
        for name in ("req_alm_05_short", "req_alm_0055_long", "req_alm_008_to_005_backwards", "req_helper", "req_123_x"):
            ids, problem = traceability.parse_test_name(name, PREFIXES)
            self.assertEqual(ids, [], name)
            self.assertNotEqual(problem, "", name)

    def test_an_unknown_prefix_is_a_problem(self):
        _, problem = traceability.parse_test_name("req_zzz_001_x", PREFIXES)
        self.assertIn("unknown requirement prefix", problem)

    def test_a_title_range_and_a_malformed_title(self):
        self.assertEqual(
            traceability.parse_text("REQ-AAA-007 to REQ-AAA-008: x", PREFIXES),
            (["REQ-AAA-007", "REQ-AAA-008"], []),
        )
        ids, problems = traceability.parse_text("REQ-AAA-7: x", PREFIXES)
        self.assertEqual(ids, [])
        self.assertEqual(len(problems), 1)


class TestSpecMarker(unittest.TestCase):
    def test_the_marker_carries_an_optional_status(self):
        cases = {
            "`REQ-CMD-012 integration`": "",
            "`REQ-CMD-012 integration pending`": "pending",
            "`REQ-CMD-012 unit untested`": "untested",
            "`REQ-CMD-012 ci retired`": "retired",
        }
        for text, marker in cases.items():
            m = requirements.MARK.search(text)
            self.assertEqual(m.group(1), "REQ-CMD-012")
            self.assertEqual(m.group(5) or "", marker)
        self.assertIsNone(requirements.MARK.search("`REQ-CMD-012 integration done`"))


class TestRetired(unittest.TestCase):
    SPEC = [
        "# Spec",
        "",
        "- The old way of logging, replaced; see elsewhere. `REQ-OPS-003 ci retired`",
        "- Every role MUST do the first thing. `REQ-OPS-001 ci`",
        "- Every role MUST do a new thing.",
    ]

    def test_a_retired_id_is_never_assigned_again_and_keeps_its_row(self):
        lines = list(self.SPEC)
        rows, missing = requirements.number("operations", lines, write=True)
        self.assertEqual(missing, 1)
        self.assertIn("`REQ-OPS-004 ci`", lines[4], "the next id is above the retired one")
        self.assertEqual([(r[0], r[4]) for r in rows], [("REQ-OPS-003", "retired"), ("REQ-OPS-001", ""), ("REQ-OPS-004", "")])

    def test_a_retired_requirement_is_exempt_from_tests(self):
        status, errors = traceability.evaluate([Requirement("REQ-OPS-003", "ci", "retired")], [])
        self.assertEqual(status["REQ-OPS-003"], ("retired", []))
        self.assertEqual(errors, [])

    def test_an_id_that_leaves_the_index_is_reported(self):
        index = "| `REQ-OPS-001` | ci | retired | x | y |  |\n| `REQ-OPS-002` | ci | pending | x | y |  |\n"
        self.assertEqual(requirements.vanished(index, ["REQ-OPS-002"]), ["REQ-OPS-001"])
        self.assertEqual(requirements.vanished(index, ["REQ-OPS-001", "REQ-OPS-002"]), [])


class TestTree(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.status, cls.errors = traceability.trace(fixture_requirements(), PREFIXES, TREE)

    def failures_about(self, needle):
        return [e for e in self.errors if needle in e]

    def assert_proves_nothing(self, rid):
        self.assertEqual(self.status[rid], (PENDING, []), rid)
        self.assertEqual(self.failures_about(f"{rid}: marked pending"), [], rid)

    def test_tests_vectors_and_titles_implement_what_they_name(self):
        for rid in ("REQ-AAA-001", "REQ-AAA-003", "REQ-AAA-005", "REQ-BBB-002", "REQ-BBB-004", "REQ-BBB-006"):
            self.assertEqual(self.status[rid][0], IMPLEMENTED, rid)
        self.assertEqual(self.status["REQ-BBB-006"][1], ["conformance/read.yaml", "req_bbb_006_read_vectors"])

    def test_any_test_attribute_makes_a_test(self):
        self.assertEqual(self.status["REQ-AAA-012"], (IMPLEMENTED, ["req_aaa_012_an_async_test"]))

    def test_an_ignored_test_fails_and_proves_nothing(self):
        self.assertEqual(len(self.failures_about("is ignored, so it proves nothing")), 2)
        self.assert_proves_nothing("REQ-AAA-010")

    def test_a_plain_function_named_for_a_requirement_fails(self):
        self.assertEqual(len(self.failures_about("'req_aaa_011_a_plain_function' is named for a requirement but is not a test")), 1)
        self.assert_proves_nothing("REQ-AAA-011")

    def test_a_test_in_a_comment_or_a_string_proves_nothing(self):
        self.assert_proves_nothing("REQ-AAA-013")

    def test_a_commented_out_e2e_test_proves_nothing(self):
        self.assert_proves_nothing("REQ-BBB-008")

    def test_a_skipped_describe_and_its_tests_prove_nothing(self):
        self.assert_proves_nothing("REQ-BBB-009")

    def test_a_describe_counts_only_with_a_live_test_in_it(self):
        self.assert_proves_nothing("REQ-BBB-010")
        self.assertEqual(self.status["REQ-BBB-013"][0], IMPLEMENTED)

    def test_a_step_counts_only_inside_a_live_test(self):
        self.assertEqual(self.status["REQ-BBB-011"][0], IMPLEMENTED)
        self.assert_proves_nothing("REQ-BBB-012")

    def test_a_test_that_skips_itself_and_a_title_in_a_string_prove_nothing(self):
        self.assert_proves_nothing("REQ-BBB-014")

    def test_a_vector_counts_only_through_a_reader_that_names_the_requirement(self):
        self.assert_proves_nothing("REQ-BBB-015")

    def test_a_vector_no_test_reads_names_nothing(self):
        self.assert_proves_nothing("REQ-BBB-007")

    def test_a_ci_requirement_is_proven_by_a_script_test_not_a_mention(self):
        self.assertEqual(self.status["REQ-CCC-001"], (IMPLEMENTED, ["test_req_ccc_001_the_gate_exists"]))
        self.assert_proves_nothing("REQ-CCC-003")
        self.assertEqual(self.status["REQ-AAA-008"][0], UNTESTED)

    def test_a_skipped_script_test_fails(self):
        self.assertEqual(len(self.failures_about("'test_req_ccc_003_a_skipped_gate_test' is skipped")), 1)

    def test_a_script_test_proves_only_a_ci_requirement(self):
        self.assertEqual(len(self.failures_about("proves only a ci requirement, and REQ-AAA-002 is unit")), 1)

    def test_a_range_wider_than_eight_fails(self):
        self.assertEqual(len(self.failures_about("range 001_to_009 is wider than 8")), 1)

    def test_a_title_range_across_two_specs_fails(self):
        self.assertEqual(len(self.failures_about("'REQ-AAA-001 to REQ-BBB-002' spans more than one spec")), 1)

    def test_a_new_untested_marker_outside_the_baseline_fails(self):
        self.assertEqual(len(self.failures_about("REQ-AAA-009: marked untested but not in scripts/untested-baseline.txt")), 1)
        self.assertEqual(self.failures_about("REQ-AAA-008: marked untested"), [])

    def test_a_baseline_entry_no_longer_untested_fails(self):
        self.assertEqual(len(self.failures_about("REQ-AAA-005: listed in scripts/untested-baseline.txt")), 1)

    def test_a_stale_pending_marker_fails(self):
        self.assertEqual(len(self.failures_about("REQ-AAA-006: marked pending but named by")), 1)

    def test_an_unknown_id_fails(self):
        self.assertEqual(len(self.failures_about("names REQ-AAA-099, which no spec defines")), 1)

    def test_malformed_names_and_titles_fail(self):
        self.assertEqual(len(self.failures_about("malformed identifier '07'")), 1)
        self.assertEqual(len(self.failures_about("unknown requirement prefix 'zzz'")), 1)
        self.assertEqual(len(self.failures_about("demo.spec.ts:7: malformed identifier 'REQ-BBB-5'")), 1)

    def test_an_unmarked_requirement_no_test_names_fails(self):
        self.assertEqual(len(self.failures_about("REQ-BBB-005: no test names it")), 1)

    def test_review_requirements_are_exempt(self):
        self.assertEqual(self.status["REQ-CCC-002"][0], EXEMPT)

    def test_nothing_else_fails(self):
        self.assertEqual(len(self.errors), 15, "\n".join(self.errors))


if __name__ == "__main__":
    unittest.main()
