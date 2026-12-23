---
status: draft
type: spec
depends-on: [alarm-engine, tag-engine, deployment, security, operations, cli]
---

# Notifications

How an annunciated alarm reaches a person who is not looking at a screen —
a farmer's phone, over a farm's internet link that comes and goes — and how
that person learns when IRON itself has gone quiet. Telegram is the first
channel; email, SMS, and webhooks are later channels behind the same rules.

Notification is the far end of the READ path. It sits behind the
[notification hook](alarm-engine.md#annunciation-and-notification)
(`REQ-ALM-020`): it receives committed journal entries and sends text to
people. It holds no handle that writes — no command sender, no journal
handle that changes an alarm — and it is built as the `iron-notify` library,
which the crate-graph check of `REQ-RWS-001` covers as a READ-path crate. An
alarm notifies; it never acts ([alarm-engine.md](alarm-engine.md#the-prime-rule-alarms-notify-they-never-act)).

Where it is decided how it is built — the HTTP client, TLS, and the queue's
store — is [ADR 0023](../decisions/0023-notification-delivery.md).

## Configuration

Notification is configured in one optional file, `config/notifications.yaml`:

```yaml
recipients:
  shift_operator:
    telegram: 123456789             # a private chat with the bot
  plant_manager:
    telegram: -1001234567890        # a group the bot is a member of
policies:
  critical:                         # alarms of priority 1
    - notify: [shift_operator]      # at once
    - after: 5m                     # still unacknowledged and active after 5 minutes
      notify: [plant_manager]
  high:                             # priority 2
    - notify: [shift_operator]
liveness:
  every: 24h                        # an "IRON is running" message at least this often
  notify: [shift_operator]
  ping_every: 5m                    # the dead-man's-switch ping, when IRON_PING_URL is set
link: https://iron.example.farm     # optional; without it, messages carry no URL
```

| Field | Meaning |
|---|---|
| `recipients.<name>.telegram` | A Telegram chat id: an integer (a person's private chat with the bot is positive, a group's is negative) or a public channel's `@username` |
| `policies.<name>` | The steps for one alarm priority: `critical` is priority 1, `high` 2, `medium` 3, `low` 4 |
| step `after` | How long after the episode starts (below) the step is due; absent means at once |
| step `notify` | Recipient names |
| `liveness.every` | The longest time between two "IRON is running" messages (default `24h`) |
| `liveness.notify` | Who receives them; absent or empty means no liveness message |
| `liveness.ping_every` | Interval of the dead-man's-switch ping (default `5m`) |
| `link` | An `https://` base URL of this site's UI, appended to alarm messages; absent means no URL in any message |

The file is optional, so the complexity budget holds ([cli.md](cli.md)):
**without it, IRON sends no notification at all**, and annunciation in the
UI is unaffected. There is no sane default to fall back on — a default needs
a chat id, and only the site knows its people. A priority with no policy
is annunciated in the UI and sent to no one.

- `iron validate` MUST check `config/notifications.yaml`: known fields
  only; every recipient name a path segment with exactly one address; a
  Telegram address an integer or `@` followed by a name; policies named
  `critical`, `high`, `medium`, or `low`, each a non-empty list of steps;
  every name in a `notify` list a defined recipient; `after`, `every`, and
  `ping_every` durations, `every` and `ping_every` above zero; within a
  policy, `after` strictly increasing from step to step; `link` an
  `https://` URL. `REQ-NTF-001 integration`
- Configuration MUST NOT carry a secret: a field named `token`, anywhere in
  the file, is an error whose hint names the environment variable. The bot
  token comes only from `IRON_TELEGRAM_TOKEN` and the ping URL only from
  `IRON_PING_URL` ([deployment.md](deployment.md#environment-variables)),
  because configuration lives in Git and a secret in Git is published. `REQ-NTF-002 integration`
- `iron server` MUST refuse to start — exit 1, nothing started — when
  `config/notifications.yaml` names a Telegram recipient and
  `IRON_TELEGRAM_TOKEN` is unset or empty, with a diagnostic at that
  recipient whose hint names the variable. A site that says whom to wake
  but cannot reach them is a commissioning error, found at start rather
  than ten minutes into an outage. `iron validate` does not check it: the
  environment of the machine that validates is not the server's. `REQ-NTF-024 integration`

A chat id is not a secret — it is useless without the token — but it names
a person; treat the repository accordingly. A person must open a chat with
the bot (press *Start*) before it can write to them; the
[smoke procedure](../guides/telegram-notifications.md) shows how to find
the chat id.

## Routing and escalation

An **episode** is the time during which one alarm demands escalation: it
opens with an annunciated journal entry that leaves the alarm
`UNACK_ACTIVE`, and ends when the alarm is acknowledged or stops being
annunciated (shelved, removed from service, suppressed). A return to normal
**suspends** it: waking a manager for an alarm that has cleared is noise,
and the `UNACK_RTN` alarm still waits for its acknowledgment in the UI.

- An annunciated entry for an alarm whose priority has a policy, and that
  has no episode, MUST queue one message to each recipient of the
  policy's steps without `after`. An annunciated entry that leaves the
  alarm `UNACK_RTN` (a late activation, or an unshelved alarm that already
  cleared) is sent the same way and opens no episode. `REQ-NTF-003 integration`
- While an episode is open and not suspended, each step with `after` MUST
  queue its message once the episode has been open that long; the step's
  recipients are told the alarm is still unacknowledged and for how long.
  Steps are due by server time, and the episode's start, the steps already
  taken, and whether it is suspended MUST be durable: after a restart an
  episode continues from its original start, and a step that fell due
  while IRON was down is queued at once. `REQ-NTF-004 integration`
- An episode MUST end on an entry that acknowledges the alarm, shelves it,
  removes it from service, or suppresses it, and MUST be suspended by an
  entry that returns it to normal; neither queues a further step. On an
  acknowledgment or a return to normal, every recipient the episode reached
  MUST be queued one message saying so, so the people who were woken learn
  it is handled. `REQ-NTF-005 integration`
- An annunciated entry that makes the alarm `UNACK_ACTIVE` again while its
  episode is open (it went active again before anyone acknowledged it)
  MUST be sent to every recipient the episode has reached and MUST resume
  the episode with its original start, never restart it, so that a
  chattering alarm cannot postpone its escalation: steps that fell due
  while it was suspended are queued at once. `REQ-NTF-006 integration`
- Annunciated entries that are not about one alarm — alarm events lost by
  an edge, an area entering or leaving flood
  ([alarm-engine.md](alarm-engine.md#alarm-flood-control)) — MUST be sent
  to the recipients of the first step of every policy. `REQ-NTF-007 integration`
- Each journal entry MUST be routed at most once: an entry told twice, or
  told again after a restart, queues nothing the second time. The notifier
  MUST durably record the last entry it routed, in the transaction that
  queues what the entry caused, and on start route the committed entries
  after it, so an entry committed just before a crash is not lost between
  the journal and the queue. `REQ-NTF-008 integration`
- When a site starts with notifications for the first time, an alarm that is
  active and not silenced MUST be routed once, by its last annunciated entry
  and what followed it: it is news to that phone, and a step that fell due
  since is sent at once. Everything else the journal already holds MUST NOT
  be sent: it is history. `REQ-NTF-030 integration`
- The hook MUST hold at most a bounded number of told entries (default
  10 000) and never grow beyond it: when it is full it keeps no further
  entry, reports itself **behind**, and the runtime catches up from the
  journal (`REQ-NTF-008`) before the next routing, so memory stays bounded
  when delivery stalls and the journal remains the one source. Entries
  taken for routing whose commit fails MUST be routed again at the next
  attempt, before any later entry, never skipped. `REQ-NTF-023 integration`

Entries that are not annunciated — acknowledgments, shelving, suppression
changes — notify no one except as the follow-up above.

## Message content

A message is short text a person can act on from a lock screen:

```
P1 ACTIVE  reactor_01.temperature  high
High reactor temperature
Value 181.2 (limit 180)
2026-12-09 14:03:05 UTC  #1234
```

- An alarm message MUST carry the priority, what happened (active,
  returned to normal, still unacknowledged after a duration, acknowledged
  by whom), the tag path and alarm name, the alarm's configured message,
  the tag's value when the server holds one (with its quality when that is
  not `GOOD`, and the alarm's limit), the time in UTC, and the journal
  sequence number. A message MUST contain no URL other than `link` when it
  is configured. `REQ-NTF-009 integration`
- Messages are sent with Telegram's `HTML` parse mode. Every `&`, `<`, and
  `>` in text that comes from configuration or data — tag paths, alarm
  names and messages, recipient-visible errors — MUST be replaced by
  `&amp;`, `&lt;`, and `&gt;` (`"` by `&quot;`), so that no configured text
  is ever read as markup or breaks a message
  ([Telegram Bot API: formatting options](https://core.telegram.org/bots/api#formatting-options)). `REQ-NTF-010 unit`
- A message MUST be at most 4000 UTF-16 code units after entity parsing.
  The `sendMessage` limit is "1-4096 characters after entities parsing";
  the Bot API does not define a character, but it measures entity offsets
  in UTF-16 code units, so IRON counts those (an emoji counts two) and
  keeps a margin below 4096. Configured text is shortened, with `…`, before
  it is escaped, never cut inside an entity. Link previews MUST be disabled. `REQ-NTF-011 unit`

Times are UTC in v1; a site time zone is a later setting. The value is the
tag's current state when the entry is told, which can be later than the
transition itself; the entry's own time is the transition's.

## Delivery

Notifications pass through a persistent **outbound queue** in the data
directory (`IRON_DATA_DIR/notify.db`), so they survive a restart and a link
outage.

- A queued message MUST be durable before the notifier reports it queued,
  and MUST stay queued until the channel confirms delivery — for Telegram,
  a response with `ok: true`. Messages to one recipient MUST be delivered
  in the order they were queued, one request in flight per recipient. `REQ-NTF-012 integration`
- The queue MUST be bounded (default 1000 messages). When a message would exceed
  the bound, the message of the lowest priority (numerically highest) that
  was queued first — possibly the new one — MUST be dropped, counted in
  `dropped`, and the recipient's next delivered message MUST begin by
  saying how many of their notifications were dropped. A loss is reported,
  never silent. `REQ-NTF-013 integration`
- When several messages are due for one recipient, they MUST be combined,
  in order, into as few messages as the length limit allows. A flood of
  alarms, or a backlog after an outage, reaches a phone as a few messages
  rather than hundreds, and nothing is left out: combining never drops.
  A combined message that Telegram refuses with a 4xx other than 401 or
  404 MUST NOT be declared undeliverable as a whole: its members are sent
  again one by one, once, and only a member refused on its own is
  undeliverable (`REQ-NTF-017`), so one bad message never takes good ones
  with it. A dropped-messages notice counts as a member: it is held back
  while members are retried alone and rides with the next delivered
  message. `REQ-NTF-014 integration`
- After a delivery to a recipient, the next one to that recipient MUST wait
  at least 1 s, or 3 s for a group chat (a negative chat id), following
  Telegram's published guidance
  ([Bots FAQ](https://core.telegram.org/bots/faq#my-bot-is-hitting-limits-how-do-i-avoid-this)):
  one message per second in a chat, 20 per minute in a group. `REQ-NTF-015 integration`
- A response of HTTP 429 with `parameters.retry_after` MUST hold every
  delivery to that recipient for that many seconds, capped at one hour —
  a longer or malformed value cannot block an alarm for longer, and an
  attempt after the cap that is still limited simply receives a new
  `retry_after`. A 429 without it is retried like a server error. All
  scheduling arithmetic saturates rather than overflows. `REQ-NTF-016 integration`
- A transport failure, a timeout, or a 5xx response MUST be retried with
  backoff: 1 s after the first failed attempt, doubling with every further
  failure, at most 5 minutes; a success resets it. A 401 or 404 response —
  the token is wrong or revoked — is a failure of the whole channel: the
  messages stay queued and are retried at the backoff, so correcting the
  token delivers them. Any other 4xx response (the chat does not exist, the
  bot was blocked, the group moved) means the message cannot be delivered:
  it MUST be removed, counted in `undeliverable`, and its error kept as the
  channel's last error. `REQ-NTF-017 integration`

**At least once, not exactly once.** Telegram's `sendMessage` has no
idempotency key, so when a request times out after Telegram accepted it, or
IRON stops between the response and the commit that removes the message,
the message is sent again. A request abandoned at shutdown
(`REQ-NTF-028`) is one such case: if Telegram accepts it after the server
stopped waiting, the next run sends it once more. IRON accepts rare duplicates rather than
losses: a duplicate alarm costs a glance, a lost one can cost the crop.
Every message carries its journal sequence number (`#1234`), so a duplicate
is recognizable. Duplicates the notifier itself could cause are prevented
by `REQ-NTF-008`.

## Delivery failure visibility

A notification that does not arrive must be visible, never silent
(`REQ-ALM-003`). The notifier keeps the health of each channel, which the
server publishes as system tags in the reserved `_iron` area — tags hold
numbers and booleans, so the last error's text is a field of the server's
health API next to them:

| Tag | Type | Meaning |
|---|---|---|
| `_iron.server.notify.<channel>.failing` | bool | The channel's last attempt to some recipient failed and that recipient has had no success since, or recipients use the channel and it is not configured (no token; `iron server` refuses to start that way) |
| `_iron.server.notify.<channel>.queued` | uint32 | Messages waiting in the queue for the channel |
| `_iron.server.notify.<channel>.dropped` | uint32 | Messages dropped on overflow since the server started |
| `_iron.server.notify.<channel>.undeliverable` | uint32 | Messages the channel refused for good since the server started |
| `_iron.server.notify.ping.failing` | bool | The last dead-man's-switch ping failed |

No edge publishes a `notify.…` tag, so these paths cannot collide with an
edge's own system tags even for an edge named `server`.

- The notifier MUST report, for each channel, `failing`, the time it
  started failing, the last error, and the counts above, and MUST turn
  `failing` on at the first failed attempt and off at the next success
  for the recipients that failed. `REQ-NTF-018 integration`
- A channel that has been failing for 10 minutes MUST raise the
  **delivery alarm**: a priority-1 system alarm of the server, shown in the
  alarm list and logged at error level, until the channel stops failing.
  It MUST NOT be routed to the channel it is about; with no other channel
  configured, as in v1, it is local only. `REQ-NTF-019 integration`
- The bot token and the ping URL MUST NOT appear in any log line, error
  text, health field, or file the notifier writes. An error from the HTTP
  client is reported as a fixed description of its kind (`timeout`,
  `connection failed`, `invalid URL`, …), never as the client's own text,
  which can quote the URL in any normalized form; a description in a
  Telegram response has the token replaced. The HTTP client's own trace
  logging, which prints request paths, is never enabled. `REQ-NTF-020 integration`

## In the server

`iron server --role all` runs the notifier when `config/notifications.yaml`
exists, and only then: without the file there is no queue file, no
thread, and no `notify.…` tag. `iron dev` runs it the same way: a reload
stops the notifier of the old configuration with the rest of the site and
starts one for the new, so one notifier holds `notify.db` at a time; the
queue, open episodes, and the delivery alarm carry over through the file
and the journal.

- The server MUST register the notifier's hook with the alarm journal
  before the first batch is taken in, catch up from the journal at start
  and whenever the hook reports itself behind (`REQ-NTF-008`,
  `REQ-NTF-023`), and run delivery on a thread of its own, never on the
  threads that take in data or serve HTTP: a request to Telegram may block
  for its whole timeout. `REQ-NTF-025 integration`
- The server MUST sample the system tags above once per second and take
  them in as it takes in an edge's (`REQ-EDG-024`): they pass the publish
  filter with `deadband: 0`, are held by the tag engine, stored by the
  historian, and readable through the API like any system tag. `REQ-NTF-026 integration`
- The delivery alarm (`REQ-NTF-019`) MUST be the alarm `delivery` of the
  tag `_iron.server.notify.<channel>.failing`, held by the alarm journal
  like a configured alarm — listed, acknowledged, shelved, and kept across
  a restart — and MUST return to normal only when the channel stops
  failing, so a restart while delivery still fails does not clear it. It
  informs; it never acts. `REQ-NTF-027 integration`
- If the delivery thread fails (a panic), the server MUST keep running,
  raise the delivery alarm of every channel, publish the health tags with
  quality `BAD` (`failing` as `true`), and print one line saying that no
  notification is sent until the server restarts. The thread is not
  restarted: a fault that repeats on every attempt is better shown once,
  as a standing alarm, than retried in a loop, and a restart of the server
  is the deliberate retry. `REQ-NTF-029 integration`
- Shutdown MUST NOT wait for a request in flight longer than the server's
  close grace ([deployment.md](deployment.md#the-single-process-role)):
  the request is abandoned and its message stays queued, to be sent by
  the next run (`REQ-NTF-012`). `REQ-NTF-028 integration`

## Liveness: silence is not "all clear"

A phone that receives no alarm cannot tell a quiet farm from a dead server,
a dead link, or a revoked token. Two signals make silence itself mean
something is wrong.

- With `liveness.notify` set, the notifier MUST queue an "IRON is running"
  message to those recipients whenever none was queued within the last
  `liveness.every`; the time of the last one is durable, so a restart does
  not repeat it and an installation's first start sends one at once. The
  message states when the next one is due: if it does not come, the
  recipient knows to look. `REQ-NTF-021 integration`
- With `IRON_PING_URL` set, the notifier MUST send an HTTP `GET` to it
  every `liveness.ping_every` while no delivery alarm is raised. The URL
  belongs to an external dead-man's-switch service the site chooses, which
  alerts through its own channels when the pings stop — when the server,
  its link, or its notifications have failed. A ping is never retried out
  of schedule; a failed one sets `ping.failing`. `REQ-NTF-022 integration`

## Not in v1

Acknowledging from Telegram (it is an operator action, and needs identity,
roles, and inbound updates), channels other than Telegram, a site time
zone, quiet hours per recipient, and following a group's move to a
supergroup automatically (the error names the new chat id; the
configuration is corrected by hand).
