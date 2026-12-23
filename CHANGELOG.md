# Changelog

What changed for people who use IRON, and what to do about it.

## 0.1.0 (not released yet)

The first release. What works and what does not is in
[docs/status.md](https://github.com/andreiyurik/iron-concept/blob/main/docs/status.md).
IRON has never run on a real PLC or a real site.

- `iron backup FILE` saves a running site's data in one file, and
  `iron restore FILE` brings it back, here or on a fresh computer
  ([guide](https://github.com/andreiyurik/iron-concept/blob/main/docs/guides/backup.md)).
- Two IRON processes can no longer share one data directory: the second
  refuses to start.
