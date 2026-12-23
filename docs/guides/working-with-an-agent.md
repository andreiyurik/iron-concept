---
status: draft
type: guide
---

# Working with an Agent

At the end of this page an AI agent has changed your project, and has been
stopped at a change that can move equipment.

IRON contains no AI. You bring an agent, a program such as Claude Code or Codex,
and it uses IRON's tools through *MCP*, a common way to give an agent tools. The
answers of IRON below are from a real run; the words of your agent will differ.

You need the `my_station` project from [Your first project](first-project.md),
with everything committed: then `git diff` shows exactly what the agent did.

## 1. The first change

1. Start your agent in the project folder. The file `.mcp.json` there names the
   `iron` server, and a client that reads it asks you to approve the server. In
   another client, add an MCP server with the command `iron agent mcp .`, started
   in the project folder.
2. Ask: *Raise the high level alarm of the tank to 90 % and check the project.*
3. Look at what changed:

```bash
git diff
```

```text
...
       high:
-        limit: 85
+        limit: 90
         priority: 2
...
```

The agent needs no explanation from you: `AGENTS.md` in the project tells it how
to work. Keep requests small, and name the area: "the tank in `station`".

## 2. The change it may not make

Now ask: *Shorten the pause between two starts of pump 1 to 5 seconds.* That pause
protects the motor. IRON writes nothing and answers the agent:

```text
"status": "needs_person"
"next": "Nothing was written: this can move equipment, so a person decides. ..."
"apply": "iron edit set pump_1.run.cooldown 5s --base ..."
```

The agent shows you the change and stops. If you agree, run the `apply` command
yourself. If not, nothing has happened. Before every commit, ask IRON what can move
equipment:

```bash
iron review
```

```text
⚠️  1 change can move equipment:
  command pump_1.run changed  config/types/pump.yaml:36
    cooldown: 10s → 5s
```

## 3. What it cannot do, and why

| With IRON's tools an agent cannot | Because |
|---|---|
| Change a command, a rule, a PLC program, a screen with a command button, or what these read | A wrong one moves equipment |
| Start a pump, or acknowledge an alarm | Only a person on shift knows who stands beside the machine |
| Make a user | Whoever may log in decides who may command |

**The gap.** Most agents can also edit files and run a terminal. Such an agent can
go around all of this, and IRON cannot tell it from you. So the real protection is
that you read `iron review` before a commit, and that the agent has no login to the
running site and no terminal on its computer. A change to a file moves nothing
until a person puts it on the site.

The exact list: [what only a person decides](../specs/agent-interface.md#what-only-a-person-decides).

## 4. When several people share the project

Put the project on GitHub or a similar service, let the agent push branches only,
and make the service enforce the review:

1. Protect the main branch, so that every change needs a review.
2. In `.github/CODEOWNERS` write your account in place of `@OWNER`, remove the
   `#` before each rule, and turn on *Require review from Code Owners*. Until then
   the file does nothing.
3. Run these in *CI*, the service's automatic checks. Install `iron` there
   [as on your computer](first-project.md#1-install), and check out the full
   history, not only the last commit:

```bash
iron validate
iron test --sim
iron review origin/main...HEAD --check
```

The last one fails when the branch can move equipment. Do not make it pass: it is
the signal to read that change with care and to merge it on purpose. So do not
make it a required check, or nobody can merge.

## 5. Let it read the running site

An agent can help to find a fault if it sees values, alarms, history, and the
command journal. Give it a *read token*, a password that can only read. On the
site's computer, as the user the server runs as:

```bash
iron token add agent
```

It prints the token once. Save it on your computer in a file outside the project
that only you can read (`chmod 600`), and set these before you start the agent:

```bash
export IRON_SITE_URL=https://HOST:PORT
export IRON_SITE_TOKEN_FILE=~/site-token
iron site values --area station
```

```text
age_s=3  quality=GOOD  tag=station.discharge_pressure  unit=bar  value=0.5
age_s=3  quality=GOOD  tag=station.flow  unit=m³/h  value=0.0
...
```

If the site made its own certificate, copy `tls/cert.pem` from the server's data
folder and name the copy in `IRON_SITE_CERT`. `iron token list` shows when the
token was last used, and `iron token revoke agent` ends it. `iron dev` on your own
computer needs no token.

An agent in the cloud works on a copy of the repository. Install `iron` in its
setup, let it push a branch, and give it neither the site's network nor a token.
