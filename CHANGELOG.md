# Changelog

What changed for people who use IRON, and what to do about it.

## 0.1.1 (not released yet)

- New values no longer wait while the server computes averages once a minute or
  deletes old history. In 0.1.0 a site with thousands of changing values could
  show them, and their alarms, many seconds late. Nothing to do: install the new
  version, the files of the history stay as they are.

## 0.1.0 (2026-12-25)

The first release. What works and what does not is in
[docs/status.md](https://github.com/andreiyurik/iron-concept/blob/main/docs/status.md).
IRON has never run on a real PLC or a real site.

- Measured on one laptop: 2,000 changing values per second for 41 minutes
  without a loss, and 24 hours of the small greenhouse example
  ([conditions](https://github.com/andreiyurik/iron-concept/blob/main/docs/status.md#measured)).
- One command installs or upgrades IRON on a 64-bit Linux, Intel, AMD, or ARM
  ([guide](https://github.com/andreiyurik/iron-concept/blob/main/docs/guides/first-project.md#1-install)).
- `iron backup FILE` saves a running site's data in one file, and
  `iron restore FILE` brings it back, here or on a fresh computer
  ([guide](https://github.com/andreiyurik/iron-concept/blob/main/docs/guides/backup.md)).
- Two IRON processes can no longer share one data directory: the second
  refuses to start.
- **Before you upgrade a site that is older than 90 days:** 1-minute averages
  are now kept for 90 days and 5-minute averages for 365, both were 730.
  Hourly and daily averages, raw values, and alarms are kept as before.
  Older 1-minute and 5-minute averages are deleted right after the first
  start, unless `config/historian.yaml` sets its own periods. To keep them,
  write this file before the upgrade:

  ```yaml
  retention:
    aggregates_1m: 730d
    aggregates_5m: 730d
  ```

  A project that sets only `aggregates_1m` to more than 365 days now gets a
  warning; set `aggregates_5m` too. The config hash of every project changes
  once, because it covers the defaults.
- `iron test --sim` obeys `suppressed_when`: a raised alarm that is kept from the
  operator is `suppressed`, not `active`. A scenario that expected `active`
  there now fails; write `suppressed`.
- Adding `config/notifications.yaml` to a site that already ran no longer
  sends its whole old alarm journal to the phones, only the alarms that are
  active then.
