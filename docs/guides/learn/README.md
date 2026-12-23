---
status: draft
type: guide
---

# Learn PLC Logic without a Controller

Five lessons, from a blinking lamp to a station with two pumps. For a student, a
teacher, or anyone who has never programmed a controller. You need a computer with
Linux, a browser, Git, and the `iron` program, and the internet to install them and for
lesson 5.

A *PLC* is the small computer that controls a machine. You write its program in
*Structured Text*, the text language that most PLC tools share, and a test plays the
machine.

> **Read this once; it is true for every lesson.** IRON checks a PLC program and
> simulates it. No program from these pages has run on a real PLC, and nobody has
> opened an exported file in CODESYS yet. A passed test proves the logic, not the
> wiring or the protection of people and machines. Do not connect a motor to
> these programs as they are.

| Lesson | The new idea |
|---|---|
| [1. A blinking lamp](1-a-blinking-lamp.md) | The cycle, and a timer |
| [2. Start and stop](2-start-and-stop.md) | A program that remembers, and a test that finds a mistake |
| [3. A pit and a pump](3-a-pit-and-a-pump.md) | A simulated process that answers the program |
| [4. Protection](4-protection.md) | A fault that stays until a person resets it |
| [5. The pump station](5-the-pump-station.md) | One block used twice, with a screen, and the way to CODESYS |

Plan 15 to 25 minutes for a lesson. This is an estimate; no class has tried
them yet.

## Before you start

1. [Install `iron`](../first-project.md#1-install). `iron version` must print a version.
2. Git keeps the history of your files. Tell it your name and email, once: the two
   `git config` lines in [Make a project](../first-project.md#2-make-a-project).
3. Make the folder for your projects: `mkdir -p ~/iron-projects`.

The first box of a step is what you type or write into a file. The box after it is
what you see. Every file is plain text; any editor will do. Spaces at the start of a
line matter in the files that end with `.yaml`.

Each lesson ends with an exercise and a test for it. Write the test first and see it
fail, then make it pass. After each lesson save your work, in the folder of the project:

```bash
git add --all
git commit --quiet --message "Lesson 1"
```
