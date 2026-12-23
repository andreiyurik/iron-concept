---
status: draft
type: guide
---

# Working with an Agent

How to let an AI agent work on an IRON project. IRON contains no model and
calls none; the agent runs in your own tool. What each operation promises is
in [agent-interface.md](../specs/agent-interface.md).

## Before you start

1. Commit the project: `git add . && git commit -m "start"`. `iron new` has
   already made the repository.
2. Protect the main branch on your hosting service, so a change needs your
   review.
3. In `.github/CODEOWNERS`, put your account in place of the placeholder,
   uncomment the rules, and turn on review by code owners. Until you do, the
   file does nothing.
4. In CI, run `iron validate`, `iron test --sim`, and
   `iron review origin/main...HEAD --check`. The last one fails when a change
   can move equipment; that failure is your signal to read it, and you merge
   it deliberately.

## An agent on your computer

1. Check that `iron version` works in the terminal the agent's client starts
   from.
2. Open the project directory in the client. One that reads `.mcp.json`
   finds the `iron` server and asks you to approve it. For another client,
   register the command `iron agent mcp .` with the project as its working
   directory.
3. Ask for something small: "raise the high alarm of zone 1 temperature to
   34 and check it".
4. When the agent answers `needs_person`, it shows you the change and a
   command. To accept, run the command in your own terminal: it shows the
   change again and asks; type the number it shows. "I approve" in the chat accepts
   nothing. Any change to a mimic or a dashboard that has a command button
   comes this way: open it under `iron dev` and look before you commit.
5. Before you commit, run `iron review`.

## Letting it read the running site

1. On the server's host, as the service's user, run `iron token add agent`.
   It prints the token once.
2. Save the token on the agent's computer in a file outside the project,
   readable by you alone (`chmod 600`).
3. Start the agent's client with `IRON_SITE_URL=https://HOST:PORT` and
   `IRON_SITE_TOKEN_FILE` naming that file.
4. If the site has a self-signed certificate, copy `tls/cert.pem` from the
   server's data directory and name the copy in `IRON_SITE_CERT`.
5. Check it yourself with `iron site values`. The agent has the same as the
   `site` tool.
6. When you are done, run `iron token revoke agent` on the host.
   `iron token list` shows when and from where it was last used.

For a simulated site on your own computer (`iron dev`) none of this is
needed.

## A small local model

The steps are the same. These help a model with a small context:

- Give the client only the `iron` server. Its tools and `AGENTS.md` are the
  whole instruction.
- Name the area in the request, so that the model reads one area and not the
  whole plant.
- Ask for one change at a time and let it run `validate` after each.

No local model has been measured on these tasks.

## An agent in the cloud

A cloud agent works on a checkout in its own sandbox. IRON has no remote
MCP endpoint, and the agent needs no connection to your site.

1. Give the agent the repository, not the site's network.
2. Install the `iron` binary in the sandbox's setup step.
3. The agent uses the CLI, or `iron agent mcp .` if its platform starts MCP
   servers from `.mcp.json`.
4. It pushes a branch. You read `iron review origin/main...BRANCH` and merge.

## What still depends on you

Neither the MCP server nor the CLI writes a change that can move equipment
without a person at a terminal. An agent that can edit files or imitate a
terminal can get around that, so the review and the deployment are the
protection
([the full statement](../specs/agent-interface.md#what-only-a-person-decides)).
Do not give an agent your login on the site or a shell on its host.
