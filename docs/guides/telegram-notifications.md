---
status: draft
type: guide
---

# Telegram Notifications: a Smoke Test with Your Own Bot

How to check, by hand, that IRON's notifier delivers to a real Telegram
chat. The automated tests never contact Telegram — they run against a fake
server on `127.0.0.1` — so this is the only step that touches the real API,
and it is run by a person with their own bot, never by CI. What is being
tested is specified in [notifications.md](../specs/notifications.md); how
it is built, in [ADR 0023](../decisions/0023-notification-delivery.md).

Until the notifier is wired into `iron server`, the smoke test is a small
program in the repository, `crates/iron-notify/examples/telegram_smoke.rs`.
It raises one priority-1 alarm on a simulated tag, sends it and a liveness
message to one chat, acknowledges the alarm, sends the follow-up, and
prints every delivery event.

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

## 3. Run the smoke test

From the repository root, with the token still exported:

```bash
IRON_SMOKE_CHAT=<your chat id> cargo run -p iron-notify --example telegram_smoke
```

Optionally, also set `IRON_PING_URL` to the ping URL of a dead-man's-switch
service you use (for example a check at healthchecks.io); the program pings
it once.

Expected, within a few seconds:

- In Telegram, an **IRON is running** message with the time the next one is
  due, a **P1 ACTIVE** message for `smoke.temperature  high` whose text
  shows `<not markup> & no action needed` literally (proof that escaping
  works), and a **P1 ACKNOWLEDGED by smoke-test** message. The first two
  may arrive combined into one message.
- In the terminal, `telegram: delivered … queued notification(s)` lines
  and `done: … message(s) delivered`.
- The process exits with status 0.

## 4. Check the failure paths

- **Wrong token:** export a token with one character changed and run again.
  The terminal shows `delivery failed (HTTP 401: Unauthorized)` (or 404)
  with retries, the token itself never appears in the output, and after
  two minutes the program exits non-zero naming the last error.
- **Wrong chat:** set `IRON_SMOKE_CHAT` to a chat that never wrote to the
  bot. The terminal shows `cannot be delivered and were removed
  (HTTP 400: Bad Request: chat not found)` or `HTTP 403: Forbidden: …`.
- **No link:** disconnect the network and run. Deliveries fail and are
  retried with backoff; reconnect within two minutes and they arrive.

## 5. Clean up

Revoke or regenerate the token in @BotFather (`/revoke`) if it was ever
pasted anywhere but your own terminal, and `unset IRON_TELEGRAM_TOKEN`.

The program writes its queue to a fresh directory under the system's
temporary directory and removes it on success.
