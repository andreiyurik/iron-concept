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

You need the `my_station` project from [Your first project](first-project.md). Go to
it and commit everything, so that `git diff` shows exactly what the agent did:

```bash
cd ~/iron-projects/my_station
git add --all
git commit --quiet --message "Before the agent"
```

"Nothing to commit" is a good answer too: everything was saved already.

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
-        limit: 45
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
"next": "Nothing was written: this can move equipment, so only a person can accept it. ..."
"apply": "iron edit --edits '[{\"op\":\"set\",\"ref\":\"pump_1.run.cooldown\",\"value\":\"5s\"}]' --base ..."
```

The agent shows you the change and stops. If you agree, run the `apply` command
yourself, in your own terminal. It shows the change once more and asks you to type a
number. A "yes" in the chat accepts nothing. If you do not agree, nothing has happened.

Before every commit, ask IRON what the changes mean for the plant:

```bash
iron review
```

```text
⚠️  1 alarm weaker or gone:
  config/tags/station.yaml: 1 alarm changed: station.tank_level.high
    limit: 45 → 90  weaker: raised further from normal
⚠️  1 change can move equipment:
  command pump_1.run changed  config/types/pump.yaml:36
    cooldown: 10s → 5s
```

Read the first part with the same care. An alarm moves nothing, so IRON lets the agent
change or remove it without asking you, and this list is where you find out.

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

The exact list: [what only a person
decides](../specs/agent-interface.md#what-only-a-person-decides).

## Next

Several people on one project, checks on every change, and an agent that reads the
running site: [Share a site](share-a-site.md).
