---
status: draft
type: guide
---

# Save a Site, and Get It Back

One goal: your site's data in one file, on another disk, and back again on a
new computer.

You need a terminal on the computer where IRON runs. The commands below are
for the installed service. If you start IRON by hand from a folder, read
[the last section](#if-you-start-iron-by-hand) first.

## Save

1. Plug in a USB stick and type `lsblk`. The last column shows where the
   stick is mounted. If it is empty, mount the stick; `sdb1` is the name
   `lsblk` shows for yours:

   ```bash
   sudo mkdir -p /mnt/usb
   sudo mount /dev/sdb1 /mnt/usb
   ```

   If IRON later says that other users can change the folder, unmount the
   stick and add `-o umask=077` after `mount`.
2. Type:

   ```bash
   sudo iron backup /mnt/usb/farm.tar
   ```

   ```text
   saving 172.0 kB; the site keeps running
   ✅ farm is saved in /mnt/usb/farm.tar
      it is the data in /var/lib/iron
      177.7 kB, as it was at 2026-12-23 06:12:46 UTC; read back and checked
      it holds values on their way to the history, the command journal, the history, the alarms, users and tokens
      it does not hold the configuration: config/ is text you keep in Git
      the site last ran configuration 69993d8b
   to get the site back: sudo iron restore /mnt/usb/farm.tar
   ```

3. Unmount the stick before you pull it out: `sudo umount /mnt/usb`.

The site does not stop. If you do not see `✅`, there is no new backup, and
the message says why.

Keep the file where only you can reach it: it holds password hashes and
access tokens.

**The configuration is not in the file.** That is the folder with `config/`,
your tags and alarms. Keep it in Git, and push it to another computer.

## Get it back

On a new computer, first install IRON and put the project in place, as in
[deployment.md](../specs/deployment.md#the-package).

1. Stop the site: `sudo systemctl stop iron`
2. Type:

   ```bash
   sudo iron restore /mnt/usb/farm.tar
   ```

   ```text
   checking and unpacking 172.0 kB
   ✅ farm is back in /var/lib/iron, as it was at 2026-12-23 06:12:46 UTC (0 s ago)
      the data that was here before is kept in /var/lib/iron.before-restore-20261223061246
      it belongs to iron
      what happened after the backup is not in it: the history shows a gap from then until the start
      2 alarms were waiting for an acknowledgement then and are shown again, even if someone dealt with them since
      users, passwords and tokens are those of the backup; everyone has to log in again
   ⚠️  check before you start: rules in manual at the backup: none
      a rule switched to manual or back after the backup is not remembered; cooldowns count from the last command in the backup
      the configuration here is the one the backup was taken under
   next: sudo systemctl start iron
   ```

3. Read the lines with `⚠️`. A **rule in manual** is an automatic action
   somebody switched off, perhaps because a person works on the machine. If
   that happened after the backup, IRON does not know it. Go and look before
   you start.
4. If the answer says that one step is left, or that the start deletes old
   history, do what it says now. After the start it is too late.
5. Start the site: `sudo systemctl start iron`

A restore sends no command to any device. Rules and schedules work again
from the moment the site starts.

## If something goes wrong

- **The power fails during a restore.** You have the old data or the new,
  never a mix. Type the same command again.
- **"is damaged or is not a backup".** Nothing was changed. Use another file.
- **You restored the wrong file.** The data from before is still there, under
  the name the answer showed. With the site stopped:

  ```bash
  sudo mv /var/lib/iron /var/lib/iron.wrong
  sudo mv /var/lib/iron.before-restore-20261223061246 /var/lib/iron
  ```

- **The disk gets full.** Each restore keeps the old data. When the site runs
  well, delete the `/var/lib/iron.before-restore-…` folder yourself.

Try a restore once before you need it, on a spare computer that is not
connected to the machines.

## If you start IRON by hand

With `iron dev`, open the project's folder and type:

```bash
iron backup /mnt/usb/farm.tar
iron restore /mnt/usb/farm.tar
```

The answer names the folder and says that the data is simulated: this is
not a backup of a real site.

With `iron server`, add `--data-dir` and the folder you start it with.

Stop IRON with Ctrl-C before a restore. No `sudo` is needed.

What exactly is promised: [operations.md](../specs/operations.md#backup-and-restore).
