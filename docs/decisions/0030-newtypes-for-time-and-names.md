---
status: proposed
type: decision
---

# ADR 0030 — Newtypes for Time and Names, Not Conventions

## Context

The workspace carried most of its meaning in names. A duration was an
`i64` called `timeout_ms`; an instant was an `i64` called `ts` or `now`; a
tag path, an area, an edge id, and a connection alias were all `String`; a
pair of a tag and an alarm was `(String, String)`, and a project's area
ownership was `Vec<(String, Vec<String>)>`. The compiler accepted an
instant where a duration was meant, the sum of two instants, an alias where
an edge id was meant, and a malformed path anywhere a path was expected.
Code here is written and read by language models, which follow names less
reliably than types. The WRITE path (the Command Service, ADR 0015 and
[command-path.md](../specs/command-path.md)) adds deadlines, TTLs,
cooldowns, and feedback timeouts; the cheapest time to make these mistakes
compile errors is before it lands, while the workspace is small.

## Decision

1. **`iron_domain::time` holds `Millis` and `Timestamp`.** `Millis` is a
   signed span of milliseconds; `Timestamp` is an instant, milliseconds
   since the Unix epoch, UTC. Both wrap `i64` and are `Copy` and `Ord`.
   Arithmetic is named and saturating or checked:
   `Timestamp::saturating_add(Millis)`, `saturating_sub(Millis)`,
   `checked_add`, `checked_sub`, and `later.saturating_since(earlier) ->
   Millis`. There are no operator impls and no `From` between the two or
   from a bare integer: two instants cannot be added, an instant is never
   passed where a span is expected, and a raw number becomes either only
   through `Timestamp::from_epoch_ms` or `Millis::from_ms`. Neither has
   `Display`: every place that prints one says which form it prints
   (`epoch_ms()`, `as_ms()`, or the configuration form `Millis::text()`),
   so no message or JSON field changes by accident. `Millis::parse` and
   `Millis::text` replace the free functions `duration_ms` and
   `duration_text` (`REQ-TAG-014`); `std::time::Duration` stays the type
   for timers and sockets, converted by `to_duration` and `from_duration`.
2. **`iron_domain::path` holds the names.** `TagPath` is a validated
   dotted path of at least two non-empty segments; its first segment is
   the area ([tag-model.md](../specs/tag-model.md)). The grammar is
   exactly what the validator already accepts — the specification fixes no
   character set for area and tag names, so none is invented here.
   `CommandPath` has the same grammar and a separate type, so a command is
   never looked up as a tag. `AreaName` is one non-empty segment without a
   dot. `EdgeId` and `Alias` are one segment of the stricter grammar
   `[a-z][a-z0-9_]*` that [transport.md](../specs/transport.md) and
   [protocol-drivers.md](../specs/protocol-drivers.md) require; the
   literal-host rule (`REQ-DRV-019`) is `Alias::of_host`. Each type is
   built only by `parse` (also `FromStr`), and exposes `as_str`,
   `Display`, `AsRef<str>`, and `Borrow<str>` so a map keyed by the type
   is looked up with text without allocating. There is no
   `Deref<Target = String>` and no `From<String>`. System paths are built
   from typed parts — `TagPath::system(&EdgeId)`, `.segment(&Alias)`, and
   `.leaf(Leaf)` — where `Leaf` and `Segment` are `const`-validated
   literals, so a misspelt system path fails to compile.
3. **Named structs replace tuples that carried meaning:** `Ownership {
   edge, areas }` (transport configuration, the tag engine, the derived-tag
   split), `AlarmKey { tag, alarm }` (journal, notification episodes, the
   standing-alarm set, `iron test`), `NamedAlarm { name, def }` (a tag's
   alarms), `TagValue { tag, value }` (system tag samples), `yaml::Member
   { key, value }` (configuration fields as written, the manifest, edits),
   `Condition`/`Suppression` (the journal's suppression inputs), and the
   validator's `FeedbackRef`.
4. **Types stop at the boundary, formats do not change.** SQLite columns,
   the JSON API, the transport message shapes, `iron explain`, and the
   conformance vectors are unchanged; conversion happens where a value
   crosses into SQL or JSON (`epoch_ms()`, `as_str()`), and a path read
   back from a store is parsed, so a corrupt row is a read error rather
   than a malformed value. The configuration model keeps its rendered
   `Declaration`; the manifest stays a text rendering keyed by strings.
5. **A guarantee that is now structural is no longer checked at run
   time.** The transport binding's refusal of an edge id that is not a
   segment, and the edge plan's, become `EdgeId::parse`; their error
   variants are removed and the tests that proved `REQ-TRN-018` now prove
   it at the parse.
6. **Where the types live:** in `iron-domain`, which stays free of
   dependencies and I/O. A clock is not in it: `iron_transport::Clock`
   returns a `Timestamp`.

## Alternatives

- **One generic `Name` type for every identifier.** It would stop malformed
  text but not an alias passed as an edge id, which is the confusion that
  matters on the WRITE path.
- **Operator impls (`Timestamp - Timestamp = Millis`, `Timestamp + Millis`).**
  Natural, but `i64` operators panic on overflow in debug builds and wrap in
  release; named saturating methods make the overflow policy visible at
  every call.
- **A units crate (`uom`, `chrono`).** A dependency in `iron-domain`, which
  must have none, for two types with a dozen methods.
- **Tighten the tag-name grammar to `[a-z][a-z0-9_]*` now.** Valuable, but
  it is a behavior change that needs a requirement in tag-model.md and a
  diagnostic; it is not smuggled into a refactor.

## Trade-offs

- Every boundary that serializes a value converts it explicitly; the diff
  is large and touches every crate.
- `TagPath::area()` allocates an `AreaName`; hot paths use `in_area` and
  `in_any`, which compare without allocating.
- `Borrow<str>` lets a map keyed by `TagPath` be queried with any text.
  The text is only a key: nothing is stored that was not parsed.
- A tag whose path has an empty segment (an empty YAML key) was accepted
  before and is now reported as IRON-E004; no project that ran before is
  affected.

## Revisit when

- The specification fixes a character set for tag and area names: then
  `TagPath` and `AreaName` take the stricter grammar and the validator its
  diagnostic.
- A second channel than Telegram exists: the notification channel name
  becomes a type, and the delivery tag helpers stop returning `Option`.
- A wire binding with real serialization lands: the types gain the
  (de)serializers there, not in `iron-domain`.
