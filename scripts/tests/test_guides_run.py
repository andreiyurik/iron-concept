import os
import tempfile
import time
import unittest
from unittest import mock

from tests.test_gates import load, text, workflow

guides_run = load("guides_run", "scripts/guides-run.py")
NOT_RUN = "scripts/tests/fixtures/guides/not-run.txt"
IRON = """\
#!/bin/sh
case "$1" in
  validate) echo "✅ 1 tag"; echo "one line more"; [ -e broken ] && [ -e seen ] && exit 1; touch seen ;;
  test) grep -q right answer.yaml && { echo "1 passed"; exit 0; }; echo "   at 6s: expected on, got off"; echo "0 passed, 1 failed"; exit 1 ;;
esac
"""
GUIDE = """\
# Guide

```bash
touch answer.yaml
iron validate
```

```text
✅ 1 tag
one line more
```

## Exercise

Write the answer:

```yaml
name: wrong
```

You are done when the answer is `1 passed`.
"""
EDITS = [("Write the answer", "answer.yaml", r"\A.*\Z", guides_run.BLOCK)]
SOLUTION = {"after": [["answer.yaml", "wrong", "right"]]}


class TestGuidesRun(unittest.TestCase):
    def read(self, guide, solution=SOLUTION):
        with tempfile.TemporaryDirectory() as place:
            iron = os.path.join(place, "fake-iron")
            for path, content in ((iron, IRON), (os.path.join(place, "guide.md"), guide)):
                with open(path, "w", encoding="utf-8") as target:
                    target.write(content)
            os.chmod(iron, 0o755)
            solution = {"guide.md": solution}
            edits = {"guide.md": EDITS}
            return guides_run.read_path(iron, place, [("guide.md", None)], edits, solution)

    def fails(self, words, guide, **options):
        with self.assertRaises(guides_run.Stale) as raised:
            self.read(guide, **options)
        self.assertIn(words, str(raised.exception))
        return str(raised.exception)

    def test_req_ops_027_ci_runs_the_guides_with_the_built_program(self):
        steps = [line.strip() for line in workflow(".github/workflows/ui.yml").splitlines()]
        ours = steps.index("- name: The beginner's guides do what they say")
        self.assertEqual(steps[ours + 1], "run: python3 scripts/guides-run.py --iron target/debug/iron")
        self.assertTrue(steps[ours + 2].startswith("- "), steps[ours + 2])
        self.assertLess(steps.index("run: cargo build --locked -p iron-cli"), ours)
        self.assertNotIn("continue-on-error", " ".join(steps))

    def test_req_ops_027_a_changed_answer_fails_with_its_file_and_line(self):
        self.assertEqual(self.read(GUIDE), [])
        self.assertEqual(self.read(GUIDE.replace("✅ 1 tag\n", "...\n")), [])
        said = self.fails("docs/guides/guide.md:8: expected:", GUIDE.replace("✅ 1 tag", "✅ 2 tags"))
        self.assertIn("got:\n✅ 1 tag\none line more", said)
        self.fails("docs/guides/guide.md:8: expected:", GUIDE.replace("one line more\n", ""))

    def test_req_ops_027_a_block_without_a_rule_fails(self):
        self.fails("guide.md:3: no rule says what to do with this block", "# Guide\n\n```yaml\nlimit: 45\n```\n")
        with self.assertRaisesRegex(guides_run.Stale, "looks for text that is gone: Write the answer"):
            guides_run.steps("guide.md", "# Guide\n", EDITS)

    def test_req_ops_027_a_block_written_another_way_is_never_dropped(self):
        for block in ("```\nx\n```", "  ```bash\n  x\n  ```", "~~~bash\nx\n~~~", "```bash title\nx\n```", "1. ```bash\nx\n```"):
            with self.subTest(block), self.assertRaisesRegex(guides_run.Stale, "^guide.md:3: "):
                guides_run.steps("guide.md", f"# Guide\n\n{block}\n\n```bash\ntrue\n```\n", [])

    def test_req_ops_027_nothing_survives_a_step_that_does_not_end(self):
        with tempfile.TemporaryDirectory() as place, mock.patch.object(guides_run, "LIMIT", 1):
            kept = os.path.join(place, "pid")
            self.fails("guide.md:3: ", f"# Guide\n\n```bash\nsleep 300 & echo $! > {kept}\nwait\n```\n" + GUIDE)
            with open(kept) as source:
                stat = f"/proc/{source.read().strip()}/stat"
            deadline = time.monotonic() + 5
            while os.path.exists(stat) and time.monotonic() < deadline:
                time.sleep(0.05)
            self.assertFalse(os.path.exists(stat))

    def test_req_ops_027_an_answer_in_a_sentence_is_a_whole_line(self):
        self.read(GUIDE.replace("## Exercise", "It ends with `✅ 1 tag`.\n\n## Exercise"))
        self.fails("expected:\n✅ 1 ta\n", GUIDE.replace("## Exercise", "It ends with `✅ 1 ta`.\n\n## Exercise"))

    def test_req_ops_027_a_sentence_that_says_a_check_finds_nothing_wrong_is_run(self):
        self.read(GUIDE.replace("## Exercise", "`iron validate` finds nothing wrong.\n\n## Exercise"))
        broken = GUIDE.replace("## Exercise", "`iron validate` finds nothing wrong.\n\n## Exercise").replace("touch answer.yaml", "touch answer.yaml broken")
        self.fails("status 1 from:\niron validate", broken)

    def test_req_ops_027_an_exercise_fails_before_its_solution_and_passes_after(self):
        self.fails("status 0 from:\niron test --sim", GUIDE.replace("name: wrong", "name: right"))
        self.fails("expected:\n1 passed", GUIDE, solution={"after": []})
        self.fails("guide.md: the exercise", GUIDE.replace("the answer is `1 passed`", "the test passes"))
        self.read(GUIDE.replace("You are done", "It fails at 6 s. You are done"))
        self.fails("at 8s: ", GUIDE.replace("You are done", "It fails at 8 s. You are done"))

    def test_req_ops_027_the_steps_that_are_not_run_are_the_reviewed_ones(self):
        found = []
        for path in guides_run.PATHS:
            for guide, until in path:
                steps = guides_run.steps(guide, text(f"docs/guides/{guide}"), guides_run.EDITS.get(guide, []), until)
                found += guides_run.not_run(guide, steps)
        self.assertEqual("\n".join(found) + "\n", text(NOT_RUN), f"review the change, then edit {NOT_RUN}")


if __name__ == "__main__":
    unittest.main()
