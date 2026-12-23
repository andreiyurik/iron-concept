import os
import tempfile
import unittest

from tests.test_gates import load, text, workflow

guides_run = load("guides_run", "scripts/guides-run.py")
NOT_RUN = "scripts/tests/fixtures/guides/not-run.txt"
IRON = """\
#!/bin/sh
case "$1" in
  validate) echo "✅ 1 tag"; echo "one line more" ;;
  test) grep -q right answer.yaml && { echo "1 passed"; exit 0; }; echo "0 passed, 1 failed"; exit 1 ;;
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
        steps = workflow(".github/workflows/ui.yml")
        build = steps.index("run: cargo build --locked -p iron-cli")
        self.assertGreater(steps.index("run: python3 scripts/guides-run.py --iron target/debug/iron"), build)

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

    def test_req_ops_027_an_exercise_fails_before_its_solution_and_passes_after(self):
        self.fails("status 0 from:\niron test --sim", GUIDE.replace("name: wrong", "name: right"))
        self.fails("expected:\n1 passed", GUIDE, solution={"after": []})

    def test_req_ops_027_the_steps_that_are_not_run_are_the_reviewed_ones(self):
        found = []
        for path in guides_run.PATHS:
            for guide, until in path:
                steps = guides_run.steps(guide, text(f"docs/guides/{guide}"), guides_run.EDITS.get(guide, []), until)
                found += guides_run.not_run(guide, steps)
        self.assertEqual("\n".join(dict.fromkeys(found)) + "\n", text(NOT_RUN), f"review the change, then edit {NOT_RUN}")


if __name__ == "__main__":
    unittest.main()
