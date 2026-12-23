---
status: proposed
type: decision
---

# ADR 0070 — A backup is one tar file of pinned stores, and a restore swaps the whole data directory

## Context

The data directory holds six SQLite stores that change while the site runs,
and certificates. They are separate databases, so no single transaction
covers them. A technician who barely knows a terminal must be able to save
them and get them back on a fresh computer. A backup that looks good and is
not, or a restore that leaves half of the old data, is worse than none.

## Decision

1. **Pin first, copy later.** `iron backup` opens a read transaction on every
   store, one after another, then copies each from its pinned moment with
   SQLite's online backup. In WAL mode a reader blocks no writer, so polling,
   commands, and storage go on. The moments are milliseconds apart however
   long the copy takes.
2. **The order of the pins is part of the design:**

   | Order | Store | Why it stands there |
   |---|---|---|
   | 1 | edge buffer | A sample leaves it only after the history and the alarm journal have it. Pinned first, a sample missing here is already there. The other order loses samples silently. |
   | 2 | command journal | An alarm about a command is raised after the journal entry. Pinned before the alarms, the snapshot can hold an alarm without its entry, never an entry whose alarm is lost. |
   | 3 | historian | After the buffer. |
   | 4 | alarm journal | After the buffer. An event also left in the buffer is a duplicate the journal recognises (`REQ-ALM-010`). |
   | 5 | notification queue | After the alarms, so it has seen every entry the snapshot holds. |
   | 6 | users | Depends on nothing. |

3. **The file is a plain tar:** `snapshot.json`, the stores, the
   certificates, and `SHA256SUMS`. `tar xf` and `sha256sum -c` open and check
   it without IRON. It is written under another name, synced, read back, and
   renamed. Every copied store passes `quick_check` first.
4. **A restore builds a complete new directory beside the old one,** checks
   it, makes it durable, and exchanges the two names in one system call
   (`renameat2` with `RENAME_EXCHANGE`). A kill leaves the old directory or
   the new one. The old one is kept.
5. **What must not happen again is settled before the swap.** Waiting phone
   messages are replaced by one that says how many are not sent; the queue is
   marked as having routed the whole restored journal; episodes of alarms no
   longer waiting are closed. Sessions are dropped. The buffer is marked as
   stopped uncleanly, so the start shows the gap and tells people that alarm
   events since the backup may be lost. The command journal is not touched: a
   command in flight becomes an unknown outcome at the start, as after a
   crash.
6. **Root lends its rights to nobody.** Under `sudo` the commands switch to
   the data directory's owner while they open anything in it, and to the
   owner of the surrounding folder while they restore into it. Checking each
   path for links instead would miss the ones SQLite opens itself. The
   working directory is new each time, and a folder other users can change is
   refused.
7. **`site.lock`** in the data directory is held by the running site and by a
   restore. It replaces SQLite's exclusive lock on the edge buffer, which
   kept a backup from reading it, and stops two sites from sharing a
   directory. It also records what a backup must know: site, config hash,
   and where the buffer is.

New dependency: `tar` (MIT or Apache-2.0), which brings `filetime`.

## Alternatives

- **`VACUUM INTO`.** It cannot run inside a transaction, so the stores could
  not be pinned together; a history that copies for a minute would be a
  minute apart from the buffer. It would give a smaller file.
- **Leaving the buffer out.** The start would show no gap for the lost time,
  and values waiting behind a full history would be lost without a word.
- **Asking the running server over HTTP.** It needs a login and a running
  server, and a backup matters most when something is wrong.
- **Replacing file by file.** A kill in between leaves a history and a buffer
  of different days.
- **Our own container format, or a compressed one.** Nobody could open it
  without IRON; compression can be added by any tool outside.

## Trade-offs

- A backup needs free space for the file and its largest store, and reads
  everything twice. While it copies, the write-ahead logs of the live stores
  grow.
- A restore needs room for the new data beside the old.
- Without `RENAME_EXCHANGE` (NFS, a data directory that is itself a mounted
  disk) a restore onto used data is refused, and the message says how to move
  the old folder away by hand.
- A user removed or a token revoked after the backup is back; so is an
  automatic rule a person had put in manual since. The answer says so; IRON
  cannot know what changed.
- When `IRON_BUFFER_PATH` keeps the buffer elsewhere, the restore cannot
  finish alone: `sudo` does not see the service's environment. It prints the
  one command that is left.
- A disk mounted so that everyone can write to it is refused until it is
  mounted for one user.
- Reading the file back proves what the system would return, not what a
  failing stick keeps.
- `site.lock` is new behaviour: a second site on one directory is refused,
  where it used to run with a buffer in memory.
- The buffer store now has a `-shm` file while it is open.

## Revisit when

- A backup of a real history takes longer than its site can bear: copy only
  what changed since the last one.
- People ask for backups on a timer, or sent to another computer.
