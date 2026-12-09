---
status: draft
type: guide
---

# Telegram Notifications: from Zero to a Message on Your Phone

How to make `iron server --role all` send alarms to your Telegram, and how
to check that it really does. The automated tests never contact Telegram —
they run against a fake server on `127.0.0.1` — so this is the only step
that touches the real API, and it is run by a person with their own bot,
never by CI. What IRON promises is specified in
[notifications.md](../specs/notifications.md); how it is built, in
[ADR 0023](../decisions/0023-notification-delivery.md).

You need the `iron` binary, a phone with Telegram, and a project. If you
have none yet, `iron new farm && cd farm` makes one with a simulated
temperature.

## 1. Create a bot

1. In Telegram, open a chat with **@BotFather** and send `/newbot`.
2. Choose a name and a username ending in `bot`. BotFather replies with the
   bot's **token**, of the form `123456789:AA…`. Treat it like a password:
   anyone holding it can send messages as your bot.

## 2. Find your chat id

A bot can write only to a chat that has written to it first.

1. Open a chat with your new bot and press **Start** (or send any message).
   For a group, add the bot to the group and send a message there.
2. Read the token without leaving it in your shell history, and ask
   Telegram for the bot's recent updates:

   ```bash
   read -rs IRON_TELEGRAM_TOKEN && export IRON_TELEGRAM_TOKEN
   curl -s "https://api.telegram.org/bot${IRON_TELEGRAM_TOKEN}/getUpdates"
   ```

3. In the reply, find `"chat":{"id":…`. A private chat's id is a positive
   number; a group's is negative (often starting with `-100`). If the
   result is empty, send the bot another message and repeat; if the bot
   has a webhook set, `getUpdates` returns an error instead.

## 3. Say who is told about what

Give a tag an alarm, if none has one yet — `config/tags/site.yaml`:

```yaml
site:
  temperature:
    source: sim://sine:15:25:60s
    type: float32
    unit: °C
    range: [0, 40]
    alarms:
      high: { limit: 30, priority: 1, message: "Greenhouse too hot" }
```

Create `config/notifications.yaml` with your chat id:

```yaml
recipients:
  me:
    telegram: 123456789        # your chat id from step 2
policies:
  critical:                    # alarms of priority 1
    - notify: [me]
liveness:
  notify: [me]                 # an "IRON is running" message, at once and then daily
```

The chat id is not a secret, but it names a person; the token never goes
in this file (a `token:` field is an error). Check the project and see the
routing:

```bash
iron validate
iron explain --area site       # "## Notifications" says who each alarm reaches
```

## 4. Give the server the token

The server reads the token only from its environment, never from
`config/` — configuration lives in Git, and a secret in Git is published.

- **In a terminal**, as in step 2: `read -rs IRON_TELEGRAM_TOKEN && export IRON_TELEGRAM_TOKEN`.
- **As a service**, keep it in a file outside the project that only the
  service's user can read, and point the unit at it:

  ```bash
  sudo install -d -m 0700 /etc/iron
  sudo install -m 0600 /dev/null /etc/iron/secrets.env
  sudoedit /etc/iron/secrets.env     # IRON_TELEGRAM_TOKEN=123456789:AA…
  ```

  and in the systemd unit, `EnvironmentFile=/etc/iron/secrets.env`.

Without the token the server refuses to start and says where and why:

```
iron: ❌ config/notifications.yaml:3:5  recipients.me.telegram
   a recipient is reached through Telegram, but IRON_TELEGRAM_TOKEN is not set  [IRON-E092 · REQ-NTF-024]
   hint: Set the bot's token in the server's environment: …
```

## 5. Start the server and raise an alarm

With the token exported, start the site with the simulator, forcing the
temperature over its limit twenty seconds after start:

```bash
iron server --role all --sim --data-dir ./data --set site.temperature=step:20:35:20s
```

Expected:

- The terminal shows `📨 alarms are sent over telegram to 1 recipient; the
  queue is ./data/notify.db` under the `✅ … serving` line.
- Within a few seconds your phone shows **IRON is running**, with the time
  the next one is due — the first start sends one at once.
- About twenty seconds after start, **P1 ACTIVE** for
  `site.temperature  high` with "Greenhouse too hot", the value, the
  limit, the time in UTC, and the journal number (`#…`).
- The process log on stderr prints `info runtime: notifications: telegram:
  delivered … queued notification(s)` for each delivery
  ([reading the logs](reading-the-logs.md)).

Acknowledge the alarm on the dashboard (`http://127.0.0.1:4000`): the
phone receives **P1 ACKNOWLEDGED by local**. Stop with Ctrl-C; a message
still waiting is kept in `notify.db` and sent by the next start.

## 6. See whether delivery works

The server publishes the notifier's health as system tags, readable like
any tag and kept in history:

```bash
curl -s 'http://127.0.0.1:4000/api/v1/current?tag=_iron.server.notify.telegram.failing&tag=_iron.server.notify.telegram.queued'
```

| Tag | Meaning |
|---|---|
| `_iron.server.notify.telegram.failing` | the last attempt failed and nothing succeeded since |
| `_iron.server.notify.telegram.queued` | messages waiting to be sent |
| `_iron.server.notify.telegram.dropped` | messages dropped because the queue was full |
| `_iron.server.notify.telegram.undeliverable` | messages Telegram refused for good |
| `_iron.server.notify.ping.failing` | the last dead-man's-switch ping failed |

When delivery has failed for ten minutes, the dashboard's alarm list shows
the priority-1 alarm `delivery` on `_iron.server.notify.telegram.failing`,
and the terminal prints it as an error. It is never sent over Telegram —
that is what is broken — and it returns to normal by itself once a
message gets through; acknowledge it like any alarm.

## 7. Check the failure paths

- **Wrong token:** start with a token that has one character changed. The
  terminal shows `delivery failed (HTTP 401: Unauthorized)` (or 404) with
  growing retry intervals, the token itself never appears, `failing` turns
  `true`, and after ten minutes the `delivery` alarm is raised. Restart
  with the right token: the waiting messages arrive.
- **Wrong chat:** set the recipient to a chat that never wrote to the bot.
  The terminal shows `cannot be delivered and were removed (HTTP 400:
  Bad Request: chat not found)` or `HTTP 403: Forbidden: …`, and
  `undeliverable` counts them.
- **No link:** disconnect the network. Deliveries fail and are retried
  with backoff up to five minutes apart; reconnect and they arrive, in
  order, combined into as few messages as fit.

## 8. Know when IRON itself is silent

A quiet phone cannot tell a calm farm from a dead server. The daily
**IRON is running** message is one answer; a dead-man's-switch service is
the other. Create a check at a service you trust (for example
healthchecks.io), put its ping URL in the same secrets file as
`IRON_PING_URL`, and set how often IRON pings it with
`liveness.ping_every` (default `5m`). The service alerts you through its
own channels when the pings stop. The ping URL is a secret too.

## 9. Clean up

Revoke or regenerate the token in @BotFather (`/revoke`) if it was ever
pasted anywhere but your own terminal or the secrets file, and
`unset IRON_TELEGRAM_TOKEN`. Remove `./data` if it was only a trial.

Without the server, `crates/iron-notify/examples/telegram_smoke.rs` checks
the notifier library alone: `IRON_SMOKE_CHAT=<chat id> cargo run -p
iron-notify --example telegram_smoke` sends one alarm, a liveness message,
and an acknowledgment to the chat, and exits 0.
