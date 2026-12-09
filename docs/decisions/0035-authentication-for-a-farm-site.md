---
status: proposed
type: decision
---

# ADR 0035 — Authentication for a Farm Site: Local Users on the Host, Cookie Sessions, TLS Off Loopback

## Context

Commands are refused outside simulation and the server listens on
loopback only until authentication exists
([ADR 0031](0031-the-first-write-path.md)). The security spec promised
per-object roles, short-lived API tokens, a second factor, and SAML, OIDC,
and LDAP — sized for a refinery. The first sites are a greenhouse and a
pump station: a handful of people, one server, one LAN, often Wi-Fi, no
directory, no certificate authority, and nobody who administers a web
application. The rules are in
[security.md](../specs/security.md#authentication-and-authorization).

## Decision

1. **The existing four roles, one per user, site-wide.** `iron_domain`'s
   `Role` is reused; the permit is "role at least the minimum".
2. **Users live in `auth.db` in the data directory**, written by `iron
   user` on the host. Shell access to the service account is the trust
   root: it already reads every store. No file in the project, no
   endpoint that changes a user, no MCP tool.
3. **Argon2id at the OWASP minimum** (19 MiB, 2 iterations, 1 lane);
   passwords from 8 to 128 characters, a common-password list, no
   composition rule (ASVS 5.0 V6).
4. **A cookie session, not a token**: 128 random bits, stored hashed,
   `HttpOnly`, `SameSite=Lax`; cross-site forgery is stopped by the
   existing JSON-and-Origin rule. Lax, so a link from a notification
   opens the dashboard logged in.
5. **Sessions persist across restarts**: a power cut does not log out
   the screen in the barn. Idle 12 h for those who act, none for viewers;
   30 days at most.
6. **Throttle per name and source address with doubling waits capped at
   15 minutes**, not a lockout: an attacker throttles only their own
   address, never the farmer's, and unknown names are throttled alike.
7. **TLS on every non-loopback listener**, self-signed by default with
   the fingerprint logged; a site certificate when there is one. It
   accepts any `Host`, so the farm's IP address works.
8. **The first admin is made with `iron user add` on the host.** No
   default account, no first-visitor setup page.
9. **Simulation on loopback acts as `local`/`admin` without a login**,
   so `iron dev` stays one command; nowhere else is there an implicit
   actor.
10. **Commands outside simulation are served once this is built**, which
    retires `REQ-SEC-002` to `REQ-SEC-004`.
11. **One new crate, `iron-auth`**: the store, hashing, and sessions,
    used by the runtime's guard and by `iron user`, so `iron-cli` holds
    no logic and no runtime crate reaches `iron-core`. The permit and the
    expiry rules are pure, in `iron-domain`.

## Alternatives

- Users in a YAML file in the project: password hashes in Git.
- A first-run setup page: the first visitor on the LAN becomes admin.
- A default `admin` account: ASVS 5.0 6.3.2 forbids default accounts.
- Bearer tokens in browser storage: readable by any injected script.
- Plain HTTP on a "trusted" LAN: Wi-Fi is not trusted; passwords in the clear.
- Anonymous read-only kiosk mode: a second access path to audit; a viewer user does it.
- Account lockout after N failures: a denial of service against the operator.
- Throttling per user alone: one address keeps the farmer's password refused.
- A configured list of accepted host names: one more setting, and TLS already stops rebinding.
- Sessions in memory only: every restart logs out every screen.

## Trade-offs

- Adding a user needs a shell on the host.
- The browser warns once about the self-signed certificate; an active
  attacker on the LAN is stopped only if the user checks the fingerprint.
- An attacker with many addresses gets 5 guesses per name per address
  before the first wait, and one that fails 10,000 other pairs evicts its
  own count, paying 10,000 hashes for 5 more guesses.
- A flood of logins from the LAN can keep both hash slots busy, so the
  farmer's login gets 503 until it stops; an open session is unaffected.
- A stolen phone with an open viewer session reads data for up to 30 days,
  until `iron user passwd` or `remove`.
- A dashboard left open counts as activity and never idles out.

## Revisit when

- Single sign-on, per-object roles, a second factor, API tokens, or user
  management in the UI: their triggers in
  [deferred.md](../business/deferred.md).
- A site puts IRON behind its own reverse proxy that terminates TLS.
- Login traffic on a small host shows the two-hash limit is wrong.
