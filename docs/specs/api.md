---
status: draft
type: spec
depends-on: [tag-engine, historian, alarm-engine, read-write-separation, security, visual-system]
---

# HTTP and WebSocket API

What the server role offers the browser UI and anything else that reads a
running site: JSON over HTTP for current values, history, the alarm list,
and alarm operator actions, and one read-only WebSocket for live updates.
The auto-dashboard ([visual-system.md](visual-system.md)) is built on
exactly this API and nothing else. The HTTP stack is chosen in
[ADR 0021](../decisions/0021-http-stack-and-runtime-wiring.md).

> **Status:** served by `iron server --role all` ([cli.md](cli.md#iron-server)).
> Every endpoint but health and login needs a session
> ([security.md](security.md#sessions)), and a listener off loopback serves
> HTTPS only ([security.md](security.md#the-listener-and-tls)). The command
> endpoint is the Command Service's, served beside this API under the same
> refusals. Nothing else here can reach the WRITE path
> ([read-write-separation.md](read-write-separation.md)).

## Conventions

- Every endpoint is under `/api/v1/`. Bodies are JSON in UTF-8.
- Times are integers: milliseconds since the Unix epoch, UTC.
- A **tag state** is `{"value": …, "quality": "GOOD" | "UNCERTAIN" | "BAD",
  "ts": …, "clock_suspect": …}` — the tag engine's current state
  ([tag-engine.md](tag-engine.md#current-state)). `value` is a number, a
  boolean, or `null` when the sample carried none. Where a tag state is
  expected, `null` means the tag is **unknown**: the server has no current
  state for it, or it lapsed (`REQ-ENG-013`).
- An **alarm view** is `{"tag", "alarm", "priority", "message", "cause",
  "consequence", "operator_action", "state", "active", "unacknowledged",
  "shelved_until", "out_of_service", "suppressed", "annunciated"}`:
  the configuration of one alarm and its journal state
  ([alarm-engine.md](alarm-engine.md#alarm-state-machine-isa-182)), with
  `state` one of `NORMAL`, `UNACK_ACTIVE`, `ACK_ACTIVE`, `UNACK_RTN`, and
  `null` for absent rationalization fields and for `shelved_until` when
  the alarm is not shelved.
- Every error response MUST carry a 4xx or 5xx status and the body
  `{"error": {"code": "…", "message": "…"}}` — including the server's own
  refusals of an unknown path (404, `not_found`), a wrong method (405,
  `method_not_allowed`), and an oversized body (413, `too_large`). `code`
  is stable, `message` is for people. `REQ-API-014 integration`
- A change that removes or renames a field, changes what a field means, or
  requires a client to send something new MUST get a new version — the
  `/api/v2/` prefix and a new WebSocket protocol number. Adding a field is
  not a change of version, and a client ignores fields it does not know. `REQ-API-001 review`

## Requests the server refuses

A listener off loopback serves TLS
([security.md](security.md#the-listener-and-tls)). A loopback port is
reachable by every web page the operator's browser opens, so two
browser attacks are refused at the door:

- On the plain-HTTP loopback listener, a request whose `Host` header is not `localhost` or a loopback IP
  address — optionally with the port the server listens on, and no other
  port — MUST be refused with status 421 and code `host`, and a request in
  absolute form (`GET http://…/`) with status 400 and code `absolute_uri`,
  before any handler runs. This defeats DNS rebinding, where a
  hostile name resolves to `127.0.0.1` to read the API. `REQ-API-002 integration`
- A `POST` MUST carry `Content-Type: application/json`, or it is refused
  with status 415. A `POST` or a WebSocket upgrade that carries an `Origin`
  header MUST be refused with status 403 and code `origin` unless the
  origin is `http://` — `https://` on a TLS listener (`REQ-SEC-016`) —
  followed by the request's own `Host`. A page on
  another site can therefore neither act on an alarm nor open the live
  feed. `REQ-API-003 integration`

A program reads with a [read token](security.md#read-tokens) in
`Authorization: Bearer …`.

## Endpoints

| Method and path | Answers |
|---|---|
| `GET /api/v1/health` | `{"status": "ok", "api": 1}` |
| `POST /api/v1/login` | start a session ([security.md](security.md#sessions)) |
| `POST /api/v1/logout` | end this session |
| `GET /api/v1/session` | `{"identity", "role"}` of the requester |
| `GET /api/v1/tags` | the configured tags |
| `GET /api/v1/current` | current state of tags |
| `GET /api/v1/history` | the historian's raw items or rollup buckets for one tag |
| `GET /api/v1/alarms` | every configured alarm and the areas in flood |
| `POST /api/v1/alarms/{tag}/{alarm}/{action}` | an operator action on one alarm |
| `GET /api/v1/ws` | the WebSocket |
| `GET /api/v1/dev` | the `iron dev` status; 404 `not_found` from a server that is not `iron dev` |
| `GET /api/v1/dashboards` | the project's dashboards, whole |
| `GET /api/v1/mimics` | the project's mimics, `{"name", "title"}` each |
| `GET /api/v1/mimics/{name}` | one mimic as sanitized SVG |
| `GET /api/v1/dev/mimics/{name}` | `iron dev` only: a mimic's file text and its hash |
| `POST /api/v1/dev/edits` | `iron dev` only: a request of edit operations, or its dry run |
| `GET /api/v1/commands` | the declared commands and the latest journal records |
| `POST /api/v1/commands` | a command request to the Command Service |
| `GET /api/v1/commands/{id}` | one command's journal record |
| `GET /api/v1/field` | the field verification checklist and its progress (pending) |
| `POST /api/v1/field/{tag}/{step}` | a field verification result for one step (pending) |
| `POST /api/v1/field/report` | write the commissioning report into the project (pending) |

### Tags

- `GET /api/v1/tags` MUST answer `{"site": …, "simulation": …, "tags": [...]}` with one entry
  for every tag the project configures, ordered by path:
  `{"path", "area", "type", "unit", "description", "range",
  "decimals", "origin", "simulated", "alarms"}`, where `decimals` is how many to show
  (`REQ-VIS-043`), `null` for a bool, `origin` is `source` or `derived`, `simulated` is `true`
  when the `source` is `sim://` and the value therefore invented, `range` is
  `[min, max]` or `null`, `unit` and `description` are `null` when the tag
  has none, and `alarms` lists `{"name", "priority", "message", "limit"}`
  with `limit` the alarm's threshold, `null` for a state alarm. It is
  what a client needs to lay out a screen with zero configuration
  (`REQ-VIS-001`). `simulation` is `true` under `--sim` and `iron dev`, where
  every value is invented and no command reaches a device. `REQ-API-004 integration`

### Current state

- `GET /api/v1/current` MUST answer `{"now": …, "tags": {path: state}}`
  with the tag engine's current state of each tag named by a `tag` query
  parameter (repeatable), or of every configured tag when none is named;
  an unknown tag is `null`. A named tag that is neither configured nor a
  system tag (`_iron.…`) the server has received a sample for is refused
  with 404 and code `unknown_tag`. `REQ-API-005 integration`

### History

`GET /api/v1/history?tag=…&from=…&to=…&width=…` reads the historian
([historian.md](historian.md#raw-range-query)). `width` is `raw` (the
default), `1m`, `5m`, `1h`, or `1d`.

- With `width=raw` the answer MUST be `{"tag", "from", "to", "width",
  "items": [...]}` holding exactly the items of the raw range query
  (`REQ-HIS-010`) in its order: `{"kind": "value", "ts", "value",
  "quality", "clock_suspect", "carried"}`, `{"kind": "gap", "from", "to"}`,
  and `{"kind": "lapse", "ts"}`. With a rollup width it MUST be the same
  envelope with `"buckets": [...]`, each `{"start", "covered", "avg",
  "min", "max", "last", "count", "quality"}` as the rollup defines them
  (`REQ-HIS-011`, `REQ-HIS-012`). A value is a number: the historian
  stores a `bool` tag as 0 or 1. `REQ-API-006 integration`
- The server MUST refuse with 400 a query whose `from` is not before `to`,
  a raw query longer than one day, and a rollup query of more than 10,000
  buckets, and with 404 a tag that is neither configured nor a system tag
  the server has received a sample for. Bounded queries keep
  one request from holding the historian's read connection for long. `REQ-API-007 integration`

### Alarms

- `GET /api/v1/alarms` MUST answer `{"alarms": [...], "flood": [...]}`:
  the alarm view of every configured alarm and of the server's own system
  alarms (the delivery alarm, [notifications.md](notifications.md#in-the-server);
  the historian's `full`, [historian.md](historian.md#when-the-data-disk-is-nearly-full)),
  ordered by tag and alarm name, and the areas in flood (`REQ-ALM-022`).
  The view carries `since`, the time of the alarm's latest condition
  change (activation or return to normal) in epoch milliseconds, `null`
  for an alarm that never was active. `REQ-API-008 integration`
- `POST /api/v1/alarms/{tag}/{alarm}/{action}`, with `action` one of
  `acknowledge`, `shelve`, `unshelve`, `remove-from-service`, and
  `return-to-service`, and a JSON object body — `{"duration_ms", "reason"}`
  for `shelve`, `{"reason"}` for `remove-from-service`, `{}` otherwise —
  MUST hand the action to the alarm journal (`REQ-ALM-016`) with the
  requester's identity and role ([security.md](security.md#who-acts)),
  and answer only after the journal committed it (`REQ-ALM-021`): 200 with
  the alarm view after it; 409 with the refusal's code (`role`,
  `not_unacknowledged`, `priority_one`, …) when the journal refuses; 404
  with code `unknown_alarm`; 400 for a body that does not fit the action. `REQ-API-009 integration`

An operator action changes alarm state, never machine state; it is not a
command and does not pass the WRITE path
([alarm-engine.md](alarm-engine.md#alarm-state-machine-isa-182)).

### Dashboards

- `GET /api/v1/dashboards` MUST answer `{"dashboards": [{"name", "title",
  "widgets"}]}` ordered by name, those of device types' instances included:
  each widget with its fields as in
  [visual-system.md](visual-system.md#custom-dashboards), `width` and `span`
  filled in, an absent text null, and a `faceplate` carrying the `widgets` it
  shows. It is READ: a control widget is only the command's name and value.
  `REQ-API-031 integration`

### Mimics

- `GET /api/v1/mimics` MUST answer `{"mimics": [{"name", "title"}]}` ordered
  by name, `title` being the mimic's own `<title>` or its name, and an empty
  list for a project without mimics. `GET /api/v1/mimics/{name}` MUST answer
  the validated mimic's sanitized SVG as `image/svg+xml`, or 404
  `unknown_mimic`. Both are READ: they hold no handle that writes
  ([visual-system.md](visual-system.md#layer-2--svg-mimics)).
  `REQ-API-023 integration`
- Under `iron dev` a saved mimic MUST be served once it is applied like any
  saved configuration, and a save that does not validate MUST leave the last
  valid mimic served while the diagnostics are published
  ([cli.md](cli.md#iron-dev)). `REQ-API-024 integration`

### Commands

The command endpoint belongs to the Command Service
([command-path.md](command-path.md#the-command-service)). A **command
record** is `{"id", "request_id", "command", "value", "previous",
"issued_at", "ttl", "deadline", "awaits_feedback", "identity", "role",
"confirmed", "state", "final", "reason", "explanation", "outcome_unknown",
"verified", "corrections", "events"}`: `reason` is the final code and
`explanation` says it in a sentence (`REQ-CMD-036`), both null without one;
`verified` is true only for `CONFIRMED`, or an
`EXECUTED` whose read-back matched, so an in-flight `EXECUTED` with
`readback_failed` is never mistaken for proof; `state` is the latest of `ISSUED`, `DELIVERED`, `EXECUTED`,
`CONFIRMED`, `REJECTED`, `FAILED`, `EXPIRED`; `previous` is the feedback
tag's value when the command was issued; `events` lists every journal
entry `{"state", "kind", "reason", "observed", "detail", "ts"}` with `kind`
one of `issued`, `transition`, `final`, `correction`, `ignored`.

- `POST /api/v1/commands` with the JSON body `{"command", "value",
  "request_id", "confirmed", "mark"}` — `value` a number or a boolean,
  `request_id` 1–64 letters, digits, `-` or `_`, `confirmed` optional and
  `false` by default, `mark` optional ([below](#a-request-that-arrives-late)),
  no other field — MUST answer only after the journal
  committed the request: 202 with `{"command": record, "duplicate": false,
  "mark"}` when it was issued, whatever its first state; 200 with `"duplicate":
  true` and the first record for a `request_id` already used for the same
  command and value; 409 `request_id_reused` for one used for another;
  422 with the refusal's code (`out_of_limits`, `max_step`, `role`, …) and
  the journaled record when the Command Service refuses it; 404
  `unknown_command` for a command not declared; 400 `bad_body` or
  `request_id` for a body that does not fit; 503 `journal` when the
  request could not be journaled, in which case nothing was sent; 409
  `late` or `superseded` and 503 `outcome_unknown` as [below](#a-request-that-arrives-late). The
  requester's role is checked as any other rule, 422 `role`
  ([security.md](security.md#who-acts)). The body
  parser is fuzzed (`fuzz/fuzz_targets/command_request.rs`). `REQ-API-016 integration`
- `GET /api/v1/commands` MUST answer `{"enabled", "reason",
  "definitions", "commands", "attention", "manual", "manual_allowed"}`: whether commands are served
  and, when not, why; every declared command with its effective
  definition, its `protection`, and its `rules` (`{"rule", "when",
  "until", "at", "from", "to", "days", "on_delay_ms", "off_delay_ms",
  "value", "release", "manual"}`,
  `manual` true when the rule, its command, or its area is in manual);
  the 50 latest records, newest first; the ids among them
  that carry a correction; every scope in manual,
  `{"scope", "identity", "role", "reason", "ts"}`; and whether the
  caller may change manual mode. `GET /api/v1/commands/{id}` MUST answer
  `{"command": record}`, or 404 `unknown_command_id`. The live state of a
  command is read here, never from the WebSocket, which stays read-only
  (`REQ-RWS-007`). `REQ-API-017 integration`

- A rule in that list MUST carry either `when` and `until` (a condition)
  or `at`, or `from` and `to`, with `days` the day names it runs on (a
  [schedule](command-path.md#schedules)); the fields of the other kind
  are null. `REQ-API-022 integration`
- `POST /api/v1/manual` with the JSON body `{"scope", "manual",
  "reason", "mark"}` — `scope` the path of a rule, or of the command or the
  area it is declared under, `manual` true or false, `reason` optional text of at most
  200 characters, `mark` optional — MUST journal the change before it answers
  ([command-path.md](command-path.md#rules-the-automatic-operator)): 200
  with `{"manual": [...]}` as in `GET /api/v1/commands`; 409 `role` below
  `operator`; 404 `unknown_scope` for a scope no rule falls under, except
  that a scope in manual can always be taken out of it; 409 `late`, in which
  case nothing changed; 400
  `bad_body` for any other body; 503 `journal` when it could not be
  journaled, in which case nothing changed. `REQ-API-021 integration`

#### A request that arrives late

A client that stops waiting does not take its request back: the bytes may sit
in a frozen server's socket and be read minutes later, after a newer command.
Every `hello` and `alive` message of the [WebSocket](#the-websocket) carries a
`mark`, an opaque text for the server's time when it was sent; it is good for
10 s. The answers to `POST /api/v1/commands` (202, and 409 `late` and
`superseded`) carry one too. A client copies the latest `mark` it heard into the request at
the moment the person confirms it. A client without a WebSocket has no other
source of a first mark.

- A command or a change of manual mode whose `mark` the server no longer
  accepts ([command-path.md](command-path.md#the-command-service)) MUST be
  answered 409 `late` with a message that nothing was sent, or nothing changed,
  and why; one older than the last issue of the same command, 409 `superseded`
  with a message to look at the value and confirm again, which says when the
  cause was a restart and points to the stop at the equipment; `false` of a
  bool command is never `superseded`. The same `request_id`
  may be sent again with a newer `mark`. A `request_id` already journaled is
  the exception: it is answered 200 with its record, or 409
  `request_id_reused`, however old the `mark`. `REQ-API-033 integration`
- When the server cannot tell whether a command was sent, it MUST answer 503
  `outcome_unknown` with `{"error", "request_id", "id"}`, `id` null when it is
  not known, and never say that nothing was sent. Sending the same `request_id`
  again never writes twice. `REQ-API-034 integration`
- `GET /api/v1/requests/{request_id}` MUST answer `{"command": record}` for the
  command journaled under that `request_id`, however old, or 404
  `unknown_request_id`. After an unknown outcome a client asks here. `REQ-API-035 integration`

A client that sends no `mark` is served as before and loses this protection: a
request it gave up on can still be carried out whenever the server reads it.
Such a client should not send a second command until it knows the outcome of
the first.

### Field verification

The checklist behind `/field` ([field-verification.md](field-verification.md#the-checklist-field)).
A **field tag** is `{"tag", "kind", "signal", "unit", "status", "steps"}`:
`kind` is `AI` or `DI`, `status` is `verified`, `failed`, `skipped`, or
`pending`, and each step is `{"step", "instruction", "expected",
"tolerance", "result"}`, where `result` is `null` or
`{"result", "expected", "tolerance", "actual", "quality", "at", "by",
"note"}` and `result` is `pass`, `fail`, or `skip`.

- `GET /api/v1/field` MUST answer `{"tags": [...], "summary": {...}}`:
  the field tags in path order and the number of tags in each status. `REQ-API-018 integration pending`
- `POST /api/v1/field/{tag}/{step}` with a JSON object body
  `{"result": "pass" | "fail" | "skip", "note"?: text}` MUST record the
  result in the session (`REQ-FLD-007`) and answer only after the session
  file was replaced: 200 with the field tag after it; 404 with code
  `unknown_tag` or `unknown_step`; 400 with code `bad_body` for any other
  body; 503 with code `field` when the session cannot be written. `REQ-API-019 integration pending`
- `POST /api/v1/field/report` with the body `{}` MUST write the report
  for every field tag into the project (`REQ-FLD-011`) and answer
  `{"path", "markdown"}`, or 503 with code `field` when it cannot be
  written. `REQ-API-020 integration pending`

These requests pass the same `Host`, `Origin`, and content-type checks as
every other (`REQ-API-002`, `REQ-API-003`). They record what a person saw;
they change no machine state, and nothing in them is a command.

## The WebSocket

`GET /api/v1/ws` upgrades to a WebSocket carrying JSON text frames. It is
the real-time feed of [tag-engine.md](tag-engine.md#subscriptions), and it
is read-only (`REQ-RWS-007`): a client can subscribe and receive, and
there is no message for anything else.

```
server → client   {"type": "hello", "protocol": 1, "now": 1700000000000, "mark": "…"}
client → server   {"type": "subscribe", "tags": ["zone_1.air_temperature"], "alarms": true}
server → client   {"type": "snapshot", "now": …, "tags": {"zone_1.air_temperature": {…} | null},
                   "alarms": [ …alarm views… ], "flood": ["zone_1"]}
server → client   {"type": "tag", "tag": "…", "state": {…}, "coalesced": 0}
server → client   {"type": "unknown", "tag": "…", "coalesced": 0}
server → client   {"type": "alarm", "alarm": { …alarm view… }, "coalesced": 2}
server → client   {"type": "flood", "area": "zone_1", "in_flood": true, "coalesced": 0}
server → client   {"type": "alive", "now": 1700000000000, "mark": "…"}
server → client   {"type": "error", "code": "unknown_tag", "message": "…", "tags": ["…"]}
server → client   {"type": "dev", "generation": 2, "config": "…", "status": "invalid",
                   "diagnostics": [ …diagnostics… ], "message": null}     (iron dev only)
```

- The server MUST send `hello` first. The only message a client may send
  is `subscribe`; on any other message, a frame that is not a JSON
  `subscribe`, or a binary frame, the server MUST close the connection
  with code 1008 and change nothing. `REQ-API-010 integration`
- A `subscribe` MUST be answered with one `snapshot` holding the state of
  every tag it names (`null` for an unknown tag) and, when `alarms` is
  true, every alarm view and the areas in flood, taken between commits as
  `REQ-ENG-009` defines; then the changes after it, each in its own
  message, with none lost between the snapshot and the first change. A
  change is a committed change of current state: when one intake batch
  carries several samples of a tag, the feed shows the latest and the
  historian keeps them all. A
  later `subscribe` replaces the subscription and gets its own snapshot. A
  `subscribe` naming a tag that is neither configured nor a system tag the
  server has received is answered with an `error` of code `unknown_tag`
  listing up to 20 of them, and the current subscription stays as it was.
  A subscription therefore never holds more keys than the site has tags. `REQ-API-011 integration`
- A connection MUST hold at most one pending message per tag, per alarm,
  and per area, as `REQ-ENG-012` defines: a newer change replaces the
  pending one, and `coalesced` says how many changes of that key the
  client did not see. A client that reads slowly receives the latest state
  of everything it watches, and the server never waits for it. The
  listener asks the operating system for a 64 KiB send buffer per
  connection, so a stalled client's backlog is the coalesced pending set,
  not seconds of stale frames held in the kernel. `REQ-API-012 integration`
- The server MUST bound what clients can make it hold: a client that has
  not sent a complete request header within 5 s is disconnected; a
  request body that has not fully arrived within 10 s is answered with 408
  and code `timeout`, and one over 64 KiB with 413; at most
  128 HTTP connections and 32 WebSockets are open at once, and one more is
  answered with 503 and code `busy` (on a TLS listener the 129th
  connection is closed unanswered, as no handshake is spent on it); a
  WebSocket message or frame larger
  than 1 MiB closes the connection with code 1009. These are fixed
  limits, sized for one site's operators, not tuning knobs. `REQ-API-013 integration`
- A connection MUST carry an `alive` message at least every 2 s, whatever else
  it carries, so that silence means a lost link and not a quiet plant: a
  frozen server or a dropped network closes nothing, and a page cannot see a
  WebSocket ping. `alive` says that the server is running and the
  link works; whether a value is fresh is still its quality's to say
  (`REQ-ENG-013`). `hello` and `alive` carry the `mark` a command copies
  ([above](#a-request-that-arrives-late)). What the page does with silence is `REQ-VIS-045`. `REQ-API-032 integration`
- When the server shuts down it closes every WebSocket with code 1001;
  when `iron dev` applies a new configuration by restarting the site
  (any change but one of mimics and dashboards alone, [cli.md](cli.md#iron-dev)), with
  code 1012; when its
  session ends, with code 4001 (`REQ-SEC-013`). A shutdown or a restart in the middle of a
  message MUST still send its code, after whatever part of the message is
  already on its way, unless the client does not take both within 1 s.
  `REQ-API-036 integration` A client
  reconnects, reads `/api/v1/tags` again, and subscribes again; the new
  snapshot replaces whatever it showed.

## iron dev status

Under `iron dev` ([cli.md](cli.md#iron-dev)) the server also says which
configuration it runs and why the files on disk are not running yet. The
**dev status** is `{"generation", "config", "status", "diagnostics",
"message"}`: `generation` counts the configurations applied since the
process started, from 1; `config` is the running configuration's hash;
`status` is `ok`, `invalid` (the saved files have errors, listed in
`diagnostics` in the format of `iron validate --json`), or `refused` (the
files validate but cannot be applied — a `--set` names a tag that is gone,
the files cannot be read, or the new configuration did not start and the
last valid one was started again — explained in `message`, with a hint).

- Under `iron dev`, `GET /api/v1/dev` MUST answer the dev status, and
  every WebSocket MUST receive it as a `dev` message right after `hello`
  and again whenever it changes; a server that is not `iron dev` answers
  404 and sends no `dev` message. A client ignores a message type it does
  not know, so this is not a change of protocol (`REQ-API-001`). `REQ-API-015 integration`

## The iron dev editor

The visual editor ([visual-system.md](visual-system.md#layer-3--visual-editor))
reads and changes mimic files through two endpoints that exist only under
`iron dev`. Neither holds a command handle. The **file hash** is the 64-bit
FNV-1a of a file's bytes, as 16 lowercase hex digits (the algorithm of
[config-lifecycle.md](config-lifecycle.md#config-hash)), not that section's
config hash, which is computed from the validated project.

- `GET /api/v1/dev/mimics/{name}` MUST require the `engineer` role and
  answer `{"name", "text", "hash"}` — the file's own text and file hash —
  only while the mimic validates. The editor draws exactly that text; it
  validated, so nothing in it is dropped. A mimic that does not validate is
  not opened for editing: the answer is 422 `invalid_mimic` with the
  diagnostics in the format of `iron validate --json`, so markup that did
  not validate never reaches a browser
  ([ADR 0043](../decisions/0043-svg-mimics-are-validated-not-cleaned.md)),
  and the editor shows them with `file:line` beside the last valid mimic
  (`REQ-API-024`), read-only until the file is fixed in text. An unknown
  name is 404 `unknown_mimic`; a server that is not `iron dev` answers 404
  `not_found`. `REQ-API-025 integration`
- `POST /api/v1/dev/edits` takes `{"file", "base", "dry_run", "edits":
  [...]}` — one file, and each edit one operation of
  [config-lifecycle.md](config-lifecycle.md#edit-operations-on-a-mimic) on
  that file — and MUST require the `engineer` role and be 404 `not_found`
  outside `iron dev`. It accepts only `config/mimics/<name>.svg` for now; any other
  file is refused 422 `invalid_edit`, nothing written. It MUST
  carry the file's base hash — or, for a mimic it creates, `null`, the
  file's absence ([config-lifecycle.md](config-lifecycle.md#edit-operations-on-a-mimic))
  — and refuse with 409 `stale_file`, writing nothing, when the file's hash
  differs or a file to be created exists; MUST apply
  every edit, in order, or none, refusing an invalid result with 422 `invalid_edit`
  and its diagnostics; and with `dry_run` MUST validate and write
  nothing. A written result answers the new file text and hash. `REQ-API-026 integration`
- A written mimic MUST be applied by the server before it answers, in
  place ([cli.md](cli.md#iron-dev)), not when the file watcher next polls,
  and the watcher MUST NOT apply the same files again: one write is one
  apply, one generation, and one `dev` message. The server applies the
  written mimic over the files that run, so a save of another file still
  waits for the watcher to settle on it; it applies nothing when the mimic
  on disk is no longer the text it wrote, and nothing for a request whose
  client stopped waiting. The answer's `applied` says which happened, and
  `served` names the dev status that serves the written text, or is `null`.
  `REQ-API-027 integration`
- While another file does not validate, an edit is refused 422
  `invalid_edit` with that file's diagnostics, as every edit validates the
  whole resulting project
  ([config-lifecycle.md](config-lifecycle.md#edit-operations), `REQ-CFG-008`).
  While the files validate but are not running — refused by `--set`, a
  missing secret, or a start that failed — a mimic edit is applied in place
  over the last good configuration, and the dev status keeps its problem:
  only applying the files on disk as a whole clears it.

The request in detail: `dry_run` is `true` or `false` and may be left out
(`false`); `edits` holds 1 to 256 edits, each naming the request's `file`;
a request naming two files, or with no edit or more than 256, is 400
`bad_body`. An element is an `id` (a string) or a position (a list of child
indexes, `[]` for the root). Each edit carries `op` and `file` and exactly
one of these sets of fields; an unknown key is refused:

| `op` | Fields | Does |
|---|---|---|
| `set` | `element`, `attribute`, `value` | sets an attribute |
| `set` | `element`, `text` | sets the text of a `text` or `tspan` |
| `remove` | `element` | removes the element |
| `remove` | `element`, `attribute` | removes the attribute |
| `add` | `parent`, `index`, `fragment`, and optionally `exact` (`skip`, `before`, `after`, [placed exactly](config-lifecycle.md#edit-operations-on-a-mimic)) | inserts one element |
| `add` | `page` (`[width, height]`) | creates the file |

The answer is `{"written", "hash"}` for a dry run, `written` being
`false`, and `{"written", "hash", "text", "applied", "served"}` for a
write: `hash` is the file's hash after the edits — the hash a dry run
would write — and `text` the file's text, so the editor needs no second
read. An edit that leaves the file as it was writes nothing and is applied
like any other. `applied` is one of:

| `applied` | Means | `served` |
|---|---|---|
| `in_place` | the written mimic was swapped in, a new generation | `{"generation", "config"}` of the new dev status |
| `unchanged` | the running configuration already serves it | `{"generation", "config"}` of the dev status |
| `superseded` | another program saved the mimic again before the apply; nothing was applied, the watcher applies what is on disk | `null` |
| `not_applied` | the written mimic does not apply over the running files (it needs a file the watcher has not applied yet, or the site stopped); the watcher applies the files once they settle | `null` |
| `restarting` | the site began to restart while the write waited; the dev status reports the generation that serves it | `null` | A role below `engineer` is refused 403 `role`; a body of another
shape, 400 `bad_body`. The diagnostics of a 422 are a `diagnostics` list
beside `error`. The file is written whole to a new file beside it and
renamed over it, so the change is all or nothing and the `iron dev` reload
never reads half a file; just before the rename the file on disk is hashed
again and a change is refused `stale_file`. Known limit: a program that
writes the file between that check and the rename is overwritten. A request
over several files arrives with the feature that needs one, the editor's P2
tag table, together with its rule for changing them all or none.

## What the API does not have yet

Browsing the
alarm journal, runtime adjustments
([config-lifecycle.md](config-lifecycle.md)), and generated client types
([ADR 0010](../decisions/0010-svelte-for-the-ui.md)). Each arrives with the
feature that needs it.
