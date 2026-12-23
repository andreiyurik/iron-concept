---
status: draft
type: guide
---

# Your First Project

At the end of this page you have a simulated pump station running on your own
computer, one change of your own in it, and that change saved in its history.

It takes about ten minutes after the installation. You need no
device and no PLC, the small computer in a cabinet that controls a machine. Every
step was run on Linux. The first box of a step is what you type in
a terminal; the box after it is what you see. A line with only `...` stands for
lines left out.

## 1. Install

IRON is one program, `iron`. It runs on Debian 12, Ubuntu 22.04, or a newer
64-bit Linux. On Debian and Ubuntu, first install the two tools this page uses:
curl downloads files, and Git keeps the history of your project. When it asks
`[Y/n]`, press Enter.

```bash
sudo apt install curl git
```

Then install IRON. It is a system package, so you may be asked for your password
again:

```bash
curl -fsSL https://github.com/andreiyurik/iron-concept/releases/latest/download/install.sh | sh
```

On another Linux, or for an account that may not install packages, this puts the
one program into your own folder, `~/.local/bin` (curl and Git must already be
there):

```bash
curl -fsSL https://github.com/andreiyurik/iron-concept/releases/latest/download/install.sh | sh -s -- --user
```

If the terminal does not find `iron` by its short name afterwards, the
installer prints one more line to run. If the download fails with error 404, no
version is published yet: see the
[releases page](https://github.com/andreiyurik/iron-concept/releases), and build
IRON from source until then.

**From source.** You need Git, [Rust](https://rustup.rs),
[Node.js 22](https://nodejs.org), and a C compiler. The build takes several
minutes:

```bash
git clone https://github.com/andreiyurik/iron-concept.git
cd iron-concept
(cd ui && npm ci && npm run build)
cargo install --locked --path crates/iron-cli
cd ..
```

Check that `iron version` prints a version. If the answer is "command not
found", close the terminal and open a new one.

## 2. Make a project

A project is a folder of text files that describe one site. Keep all your projects
side by side in one folder:

```bash
mkdir -p ~/iron-projects
cd ~/iron-projects
iron new my_station --template pump_station
cd my_station
```

```text
✅ my_station: 10 files from the 'pump_station' template
✅ a Git repository was started in it; nothing is committed yet
next: cd "my_station" && iron dev
```

[Git](https://git-scm.com) is the program that keeps the history of the files:
who changed what, and when. The first time you use it, tell it who you are,
then save the starting point. Saving in Git is called a *commit*, and Git prints
nothing when it worked.

```bash
git config --global user.name "Your Name"
git config --global user.email "you@example.com"
git add --all
git commit --quiet --message "Start from the pump station template"
```

The last two lines save everything, new files included. Use the same two every time,
with your own words after `--message`.

## 3. Run it

```bash
iron dev
```

```text
✅ my_station serving http://127.0.0.1:4000 — data in ./.iron
watching config/ — save a file to apply it; stop with Ctrl-C
```

Open <http://127.0.0.1:4000> in a browser and choose **Pump station**. A tank is
filling and its level moves. Scroll down to the card **Pump 1**, press **Start…**, then
**Confirm**. The card says *Confirmed*, the pump runs, and the level begins to fall.

Nothing here is real: `iron dev` reads only a simulator and never opens a
connection to a device. The word **SIMULATION** at the top of every screen says so. The pump empties the tank in about two minutes, and alarms
appear: press **Stop…**, **Confirm**, and it fills again. Leave the program running.
For the next steps open a second terminal and type `cd ~/iron-projects/my_station`.

## 4. Change one thing

The tank warns when it is 85 % full. You want to know earlier. Open the file in a
text editor, for example `nano config/tags/station.yaml` (Ctrl-O and Enter save,
Ctrl-X closes). Under `tank_level:` find `high:` and change its limit from 85 to 45:

```yaml
      high:
        limit: 45
```

The file is YAML: a name, a colon, a value. The spaces at the start of a line
matter: they show what belongs to what. `tank_level` is a *tag*, one named value
of the plant.

Save the file. The first terminal prints `applied configuration 2`, and if the
tank is more than 45 % full, the alarm appears in the browser at once. You did not
stop the program; only the simulated plant starts again from the beginning, with the
tank half full.

## 5. Break it

Now make a mistake on purpose: in the same line write `limt` instead of `limit`,
and save.

The browser shows the error and the station keeps running with the last good
files. You can ask for the same check at any time:

```bash
iron validate
```

```text
❌ config/tags/station.yaml:21:7  station.tank_level.alarms.high
   an alarm on a numeric tag needs `limit` and no `state`  [IRON-E041]
   hint: Write `limit:` with the threshold in engineering units.
❌ config/tags/station.yaml:22:9  station.tank_level.alarms.high.limt
   unknown field 'limt'  [IRON-E003]
   hint: Known fields: limit, state, priority, message, deadband, on_delay, off_delay, suppressed_when, adjustable, cause, consequence, operator_action, evidence.
6 tags, 1 command — 2 errors, 0 warnings
```

Each problem has the file, the line, what is wrong, a code, and a hint. Here one
typing mistake gives two problems: `limt` is unknown, so `limit` is missing. Write
`limit` again and save, and the error disappears from the browser.

## 6. Test it, and save the change

The project has a test: a short story about the plant with the result it must
have. IRON plays it in seconds.

```bash
iron test --sim
```

```text
✅ tank_draining
1 passed
```

`git diff` shows what you changed since the last commit: one line out, one line in.
If it fills the terminal, press `q` to leave. Commit:

```bash
git add --all
git commit --quiet --message "Warn earlier when the tank fills"
```

`git log` now shows both commits (`q` leaves it too). To undo the last one some day, type
`git revert --no-edit HEAD`: the old limit is back, and the history keeps both changes.
Stop the station with Ctrl-C in the first terminal.

## Next

- Read a real sensor: [Connect a device](connect-a-device.md).
- Warn people and move a valve: [Alarms and commands](alarms-and-commands.md).
- Describe many pumps at once: [A pump and ten more](a-pump-and-ten-more.md).
- Let an AI agent do it with you: [Working with an agent](working-with-an-agent.md).
- Run a site day and night, with logins: [Run a site as a service](quickstart.md).
