---
status: draft
type: spec
depends-on: [read-write-separation, command-path, transport]
---

# Security Architecture

Classical SCADA was designed for air-gapped networks that no longer exist.
Modern plants have IT/OT convergence, remote access, and vendor VPNs; the
attack surface is large and the legacy software was never designed for it.

IRON treats security as an architectural constraint. Every design decision is
evaluated against two questions:

1. Does this make it easier to read data without authorization?
2. Does this make it easier to send commands without authorization?

If either answer is yes, the design is wrong.

## Structural security: READ/WRITE separation

The primary security property is structural, not cryptographic. Which
layers enforce it depends on the deployment, and this table says so plainly:

| Layer | Enforcement | Default (one process) | Plant mode |
|---|---|:--:|:--:|
| Code | Write handles held only by the command executor; READ-path crates cannot depend on the Command Service (checked in CI); read-only WebSocket; separate config trees | ✅ | ✅ |
| Transport | Disjoint subject roots with per-identity authorization | — | ✅ |
| Network | OT/IT VLAN segmentation, OT→IT connection initiation only | — | ✅ |
| Hosts | Outward-facing role holds no command credentials (*deferred*) | — | optional |

The default deployment relies on the code layer alone. That is a real
boundary — it removes whole classes of bugs — but it is one process: an
attacker who gains code execution in it has everything. Sites that need
more than that need plant mode.

Full specification: [read-write-separation.md](read-write-separation.md).

## Broker authorization model

The broker carries both data and command subjects, so broker authorization is
a security boundary, not a configuration detail:

- Every connecting identity (each edge agent, iron-server, Command Service)
  has its own credentials (NKeys / mTLS client certs),
  individually revocable.
- Subject roots and what travels on each are defined in
  [transport.md](transport.md). Permissions per identity, for a site `plant`
  and an edge `edge_line1` owning the area `line1`:

| Identity | May publish | May subscribe |
|---|---|---|
| Edge `edge_line1` | `data.plant.line1.>` · `alarm.plant.line1.>` · `result.plant.line1.>` · `edge.plant.edge_line1.>` | `cmd.plant.line1.>` |
| Command Service | `cmd.>` — the only identity that can | `result.>` |
| Server READ path (tag engine, historian, alarms) | derived-tag results on `data.>` · `alarm.>` for server-detected alarms | `data.>` · `alarm.>` · `edge.>` · `result.>` |

- An edge cannot read another area's commands or forge another area's data.
- No stream may capture `cmd.>`: commands are never stored by the broker.
- All connections over TLS. Plants with elevated requirements MAY run a
  physically separate broker for `cmd.>` — the architecture does not assume
  shared transport, it merely permits it.

## Network segmentation

The diagrams below describe the plant tier, which is not built
([deferred.md](../business/deferred.md)); the default deployment is one host.

```
┌──────────────────────────────────────────┐
│  OT Zone (VLAN 10)                       │
│  PLCs · Sensors · I/O · Edge agent       │
│  No internet. No inbound from IT.        │
└──────────────────┬───────────────────────┘
                   │ Edge agent initiates outbound to NATS (OT → IT)
                   │ IT → OT: blocked by default
┌──────────────────▼───────────────────────┐
│  IT Zone (VLAN 20)                       │
│  NATS · TimescaleDB · iron-server · Audit│
└──────────────────┬───────────────────────┘
                   │ HTTPS / WSS, authenticated
┌──────────────────▼───────────────────────┐
│  Operators · Engineers · Management      │
└──────────────────────────────────────────┘
```

This is the IEC 62443 zones-and-conduits model: the only conduit from OT to IT
is the agent's outbound NATS connection, and the only path back into OT is a
command on an authorized subject, originated by the Command Service.

### Outbound to the internet: notifications only

The server reaches the internet only when notifications are configured
([notifications.md](notifications.md)): HTTPS requests to the Telegram Bot
API and, when `IRON_PING_URL` is set, to a dead-man's-switch service. Both
are outbound and initiated by the server; nothing listens for them, and no
reply can reach the WRITE path, because the notifier holds no handle that
writes. The bot token and the ping URL are secrets: they come from the
environment, never from configuration in Git, and never appear in logs.
A site that allows no internet egress configures no notifications and
loses nothing else.

### Contours: the outward-facing role holds no command credentials

The same principle, applied one level up. Anything that faces operators,
office networks, or the internet is exposed by design; the Command Service
is what must stay inside. In the default single-process deployment the two
are separated by code alone; the *deferred* split-roles
deployment ([business/deferred.md](../business/deferred.md)) separates them
by hosts:

```
┌────────────────────────────────────────────┐
│  DMZ / office VLAN                         │
│  iron server --role ui                     │   NATS: subscribe data.> only
│  dashboards · REST read · WS · MCP (read)  │   cmd.> credentials: none on this host
└──────────────────┬─────────────────────────┘
                   │ NATS only (authenticated request subject for commands)
┌──────────────────▼─────────────────────────┐
│  IT zone (protected)                       │
│  iron server --role core                   │   NATS: the only cmd.> publisher
│  Command Service · historian · alarms      │   no inbound from the DMZ except NATS
│  NATS · TimescaleDB · Audit                │
└──────────────────┬─────────────────────────┘
                   │ OT → IT outbound only (as above)
┌──────────────────▼─────────────────────────┐
│  OT zone · edge agents · PLCs              │
└────────────────────────────────────────────┘
```

Rule, for a split-roles deployment: a host that is reachable from outside
the protected zone MUST NOT hold credentials that can publish on `cmd.>`.
(The default deployment is one host and cannot satisfy this; that is the
limit stated in the table above.) A compromise of the `ui` role then
yields read access to plant data — serious, and exactly the incident the
READ/WRITE separation is designed to bound — but no ability to write to a
machine. Citadel egress: the `core` role never initiates connections toward
the DMZ. `REQ-SEC-001 integration pending`

## Authentication and authorization

Sized for a farm: a handful of people, one server, one LAN. Why this
design and not another is [ADR 0035](../decisions/0035-authentication-for-a-farm-site.md);
single sign-on, per-object roles, a second factor, and API tokens are
deferred with their triggers ([business/deferred.md](../business/deferred.md)).

> **Status:** built: `iron user`, sessions, roles on alarm actions and
> commands, and TLS off loopback. It retired `REQ-SEC-002` to `REQ-SEC-004`
> ([below](#before-authentication-retired)). The pure rules (`REQ-SEC-005`,
> `REQ-SEC-009`, `REQ-SEC-012`, `REQ-SEC-014`) are proven against
> `conformance/auth.yaml`.

### Roles

Each user has one role for the whole site. Roles are ordered viewer <
operator < engineer < admin, as in the alarm engine
([alarm-engine.md](alarm-engine.md#operator-actions)), and each role may
do everything the roles below it may.

| Role | May, beyond the role below |
|---|---|
| viewer | read every endpoint and the live feed |
| operator | acknowledge, shelve, unshelve; send a command that requires `operator` |
| engineer | remove from and return to service; send a command that requires `engineer` |
| admin | send a command that requires `admin` |

Users are managed on the host with `iron user`, never over HTTP, so
`admin` grants nothing over HTTP but the commands declared for it.

- A request MUST be permitted exactly when the requester's role is at
  least the action's minimum: `viewer` for every read, the alarm engine's
  table for an alarm action (`REQ-ALM-016`), and the command's
  `requires_role` for a command. `REQ-SEC-005 unit`
- `iron validate` MUST reject `requires_role: viewer` on a command: a
  viewer never writes. `REQ-SEC-006 integration`

### Users

- Users MUST be kept in `auth.db` in the data directory
  ([deployment.md](deployment.md#the-single-process-role)), never in the
  project, so no secret reaches Git and a project with only
  `config/tags/` stays complete. A user is a name (1–32 of `a`–`z`,
  `0`–`9`, `_`, `-`, `.`; never `local`), a role, and an Argon2id hash of
  the password in PHC string format with at least 19 MiB of memory, 2
  iterations, and parallelism 1 — the minimum of the
  [OWASP Password Storage Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html).
  A password is never stored, logged, or echoed. `auth.db` opens as every
  store does ([deployment.md](deployment.md#local-stores)) and is a store
  of record: checked with `quick_check` at start, and refused, never
  replaced, when it fails. `REQ-SEC-007 integration`
- Users MUST be changed only by `iron user add NAME --role ROLE`, `iron
  user passwd NAME`, `iron user role NAME ROLE`, and `iron user remove
  NAME`, and listed by `iron user list`, acting on the data directory as
  `iron server` does (`--data-dir`, `IRON_DATA_DIR`); a running server
  sees a change at its next request. A password is read twice from the
  terminal without echo, or once from standard input with
  `--password-stdin`; never from an argument or the environment. `iron
  user` is no MCP tool: credentials never pass through an agent. `REQ-SEC-008 integration`
- A new password MUST be refused when it is shorter than 8 or longer
  than 128 characters, or, ignoring case, equals the user name or is in a
  bundled list of at least the 3,000 most common passwords (the bundled list is
  SecLists' `10k-most-common.txt`, MIT); no composition rule applies
  ([ASVS 5.0](https://github.com/OWASP/ASVS/blob/master/5.0/en/0x15-V6-Authentication.md)
  6.2.1, 6.2.4, 6.2.5, 6.2.9). `REQ-SEC-009 unit`
- There MUST be no default account and no setup page: the first user is
  made on the host, `iron user add NAME --role admin`, by whoever runs as
  the server's service account. While there is no user the server still
  acquires and records, logs a warning naming that command at every
  start that needs a login (not under simulation on loopback,
  `REQ-SEC-019`), and answers a login with 401 `no_users` and the same hint. `REQ-SEC-010 integration`

### Sessions

- `POST /api/v1/login` with `{"user", "password"}` MUST, for a correct
  pair, start a new session — a token of 128 bits from the operating
  system's random source, stored only as its SHA-256 in `auth.db` and
  found by that hash, so no comparison of the token itself can leak
  timing — and
  answer 200 with `{"identity", "role"}` and a cookie carrying the token:
  `HttpOnly; SameSite=Lax; Path=/`, and over TLS also `Secure` under the
  name `__Host-iron_session` (`iron_session` otherwise). A wrong password
  and an unknown user MUST get the same answer, 401 `login_failed`, after
  the same hashing work. At most two password hashes run at once; a
  login that arrives while both run is answered at once with 503
  `login_busy` and `Retry-After: 1`, so a flood of logins can neither
  exhaust a small host's memory nor pile up connections. `REQ-SEC-011 integration`
- A session MUST end 12 hours after its last authenticated request for
  operator and above — a viewer's has no idle limit, so a wall screen
  stays logged in — and 30 days after login for every role; activity is
  recorded at most once a minute. A request carrying `Iron-Background: 1`
  — the UI's own polls — and a WebSocket's session check are
  authenticated without counting as activity, so an open dashboard never
  keeps an operator logged in. A clock set back never lengthens a session:
  one whose login then lies in the future ends, and an activity that lies in
  the future counts as made now. `REQ-SEC-012 unit`
- A session MUST also end at `POST /api/v1/logout`, and every session of
  a user MUST end when the user is removed or the password changed; a
  role change applies at the next request. A login overtaken by such a change
  starts no session with the old password. An ended session is refused as
  no session is, and a WebSocket opened with it is closed within 60
  seconds with code 4001, upon which the UI shows the login again. `REQ-SEC-013 integration`
- Failed logins MUST be counted per pair of submitted name and source
  address (an IPv4 address, or the /64 of an IPv6 one), whether or not
  the name is a user. After 5 consecutive failures of one pair, a login
  of that pair is refused with 429 `login_throttled` and `Retry-After`,
  without the password being checked, until 30 seconds after the last
  failure, doubling with each further failure up to 15 minutes; a
  success resets the pair. A last failure that lies in the future by the
  whole wait or more, because the clock was set back, delays nothing: the
  next failure is counted on top of the earlier ones and starts its wait by
  the new clock. After a smaller step back the wait lasts up to twice as
  long. A refused login — 429 `login_throttled`, or
  503 `login_busy` (`REQ-SEC-011`) — is no failure: it neither counts nor
  extends the wait. Failures from one address therefore never
  delay a login from another, and an unknown name is throttled as a user
  is (`REQ-SEC-011`). The counts are kept in `auth.db`, so a restart does
  not reset them, at most 10,000 pairs, the least recently failed
  dropped first. `REQ-SEC-014 unit`
- Without a valid session or [read token](#read-tokens) every endpoint MUST answer 401
  `unauthenticated` and a WebSocket upgrade MUST be refused, except `GET
  /api/v1/health`, `POST /api/v1/login`, and the UI's static files; `GET
  /api/v1/session` answers `{"identity", "role"}` for a valid session.
  No flag opens reading without a login: a wall screen is a viewer. `REQ-SEC-015 integration`
- Every `POST` MUST meet `REQ-API-003` — JSON only, a foreign `Origin`
  refused — with the origin `https://` and the request's own `Host` on a
  TLS listener. With `SameSite=Lax` this is the defence against
  cross-site request forgery; no CORS is ever granted. `REQ-SEC-016 integration`

### Read tokens

A program that reads the site — an agent, a report — carries a token
instead of a login. It is made for reading only.

- A read token MUST be made only by `iron token add NAME` on the server's
  host, which prints it once: `iron_read_` and 128 bits from the operating
  system's random source, stored only as its SHA-256 in `auth.db`. `iron
  token revoke NAME` ends it at the next request. A name is never used
  twice, and a revoked token stays in `iron token list`. `iron token` is no
  MCP tool. `REQ-SEC-022 integration`
- A request with `Authorization: Bearer iron_read_…` is judged by that token
  alone, never as a session or as `local`, whatever cookie comes with it;
  anything but one valid token gets 401 `bad_token`. Any other
  `Authorization` header, such as the basic authentication of a proxy, is
  ignored and lends nothing. A valid one acts as `token:NAME` with the `viewer`
  role, and any request with it other than a `GET`, on any route, and any
  WebSocket upgrade MUST be refused with 403 `read_only_token` before a
  handler runs. `REQ-SEC-023 integration`
- For each token `iron token list` MUST show when it was made, when and from
  where it was last used (recorded at most once a minute), and when it was
  revoked; a refused token and a refused write are in the process log.
  Unknown tokens are counted per source address and throttled as failed
  logins are (`REQ-SEC-014`), with 429 `token_throttled`; a valid token is
  never held up. `REQ-SEC-024 integration`

A read token has no expiry: it ends when a person revokes it. Whoever holds
it reads everything a viewer sees.

### The listener and TLS

- A listener on an address that is not loopback MUST serve HTTPS only,
  TLS 1.2 or 1.3, with the certificate and key of `--tls-cert FILE` and
  `--tls-key FILE`, or else with a self-signed certificate the server
  makes at its first start in `tls/` in the data directory (key `0600`),
  naming `localhost`, the listen address, and the host's name, and
  reuses after; it logs the certificate's SHA-256 fingerprint at every
  start. A pair in `tls/` that cannot be read is refused at start, never
  replaced: a new fingerprint would teach users to click through the
  warning. Plain HTTP is served on loopback only. `REQ-SEC-017 integration`
- A TLS listener MUST accept a request with any `Host`; the `Host` rule
  of `REQ-API-002` holds on the plain-HTTP loopback listener only. DNS
  rebinding gains nothing over TLS: the hostile name fails the
  certificate, and the `__Host-` cookie is never sent to it. `REQ-SEC-021 integration`

On a farm LAN the self-signed certificate keeps passwords and sessions
from anyone passively listening, Wi-Fi included. Against an active
attacker on the LAN it protects only a user who compares the fingerprint
once, when the browser first warns; nothing more is claimed. A site with
its own certificate authority or domain gives `--tls-cert`.

### Who acts

- An alarm action or a command request MUST act as the session's user
  name and role at the time of the request, which is when it has arrived
  whole: a session, a user, or a role that ended or changed while the body
  was on its way no longer counts, on any route; where a request without a
  session acts as `local` (`REQ-SEC-019`), it goes on as `local`. A body is
  read only from a requester whom the headers identify, or for a login. The
  alarm journal (`REQ-ALM-016`) and the command journal MUST record exactly
  those; nothing in a request names an identity. `REQ-SEC-018 integration`
- Where simulation and a loopback listener hold together — `iron dev`,
  `iron server --sim` on loopback — a request without a session MUST act
  as `local` with role `admin`, and the `Host` rule of `REQ-API-002`
  applies; a session, when there is one, is used instead. Nowhere else,
  except a rule's service identity (below), is there an actor without a
  login. `REQ-SEC-019 integration`
- A rule acts as its own service identity, `rule:<rule path>` with role
  `operator` ([command-path.md](command-path.md#rules-the-automatic-operator)),
  never as a user, in simulation or not.
- Outside simulation, commands MUST be served to a user whose role
  permits them (`REQ-SEC-005`), with the command executor and the
  drivers' write handles in place: authentication lifts the refusal of
  `REQ-SEC-004`, and a device is commanded only through a login or by a
  declared rule acting as its service identity (above). `REQ-SEC-020 integration`


### Before authentication (retired)

The first `iron server` shipped before authentication did, as a
loopback-only service whose every request acted as `local`, and it served
commands only under simulation
([ADR 0031](../decisions/0031-the-first-write-path.md)). Authentication
retired those rules; their identifiers stay.

- Retired: the server refused to listen off loopback. The listener rules
  of [The listener and TLS](#the-listener-and-tls) replace it. `REQ-SEC-002 integration retired`
- Retired: every alarm action acted as `local` with the role `operator`.
  [Who acts](#who-acts) replaces it. `REQ-SEC-003 integration retired`
- Retired: outside simulation every command was refused with 403
  `commands_disabled`, with no command executor and no driver write
  handle. `REQ-SEC-020` replaces it. `REQ-SEC-004 integration retired`

## Audit

Every WRITE action is journaled append-only before transmission, with the
availability-first policy specified in [command-path.md](command-path.md).
Configuration changes are audited by construction: configuration lives in Git
— author, diff, timestamp, and review are properties of the medium.

## Memory safety at the edge

The component with direct access to PLCs is written in Rust. Memory-safety
vulnerabilities account for the majority of critical CVEs in C/C++ codebases
(per Google's Android and Microsoft MSRC analyses); in an OT context a memory
corruption in the process that writes PLC registers is a *physical* safety
issue. Rationale: [decisions/0001-rust-for-edge.md](../decisions/0001-rust-for-edge.md).

## Standards alignment

IRON's architecture maps to IEC 62443 requirements:

| IEC 62443 requirement | IRON implementation |
|---|---|
| SL1 — Authentication | Every login is a named local user |
| SL1 — Audit log | Append-only command journal + Git config history |
| SL2 — RBAC | Four global roles; object-level roles deferred |
| SL2 — Use control | READ/WRITE separation at three layers |
| SL2 — Data integrity | TLS everywhere, PostgreSQL checksums |
| SL3 — MFA for critical ops | Deferred: no second factor yet |
| SL3 — Zones and conduits | VLAN model, single authorized conduit |
| SL3 — Update management | Git-based config, signed releases |

**IRON does not claim IEC 62443 certification.** Certification is a formal
assessment process, not a property of code. The architecture is designed to
make that assessment straightforward. The same applies to NIS2: Git-based
configuration management, documented security architecture, and a standard
update mechanism address NIS2's risk-management and incident-handling
expectations, but compliance is an operator-level process that includes
people and procedures, not just software.

## What IRON does not claim

- **IRON is not a safety system.** Safety-critical functions (emergency stops,
  SIL-rated interlocks) must remain in dedicated safety PLCs that operate
  independently of IRON. IRON can monitor safety system state but must never
  be the primary safety mechanism.
- **IRON does not eliminate all attack vectors.** A compromised operator
  workstation, a malicious insider with valid credentials, or a vulnerable
  dependency can still cause harm. IRON is one layer of defense in depth.
