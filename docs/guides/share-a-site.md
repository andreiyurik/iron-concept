---
status: draft
type: guide
---

# Share a Site

For the person who looks after a site: several people, or an agent, change its
project, and none of them can move equipment by surprise.

You need a project in Git and a running site ([Run a site as a service](quickstart.md)).

## 1. Make the service enforce the review

Put the project on GitHub or a similar service. Everyone, an agent too, pushes a
*branch*, a separate line of changes, and a person merges it.

1. Protect the main branch, so that every change needs a review.
2. In `.github/CODEOWNERS` write your account in place of `@OWNER`, remove the
   `#` before each rule, and turn on *Require review from Code Owners*. Until then
   the file does nothing. Its rules do not name every file that can move equipment, a
   device type for example; `iron review` below does.
3. Run these in *CI*, the service's automatic checks. Install `iron` there
   [as on your computer](first-project.md#1-install), and check out the full
   history, not only the last commit:

```bash
iron validate
iron test --sim
iron review origin/main...HEAD --check
```

Make the first two a required check. Put the last one in a job of its own that is not
required: it fails when the branch can move equipment, and that is the signal to read
the change with care and to merge it on purpose. A weaker or removed alarm does **not**
make it fail. It is only named in the output, so read the output of a green run too.

## 2. Let an agent read the running site

An agent can help to find a fault if it sees values, alarms, history, and the
command journal. Give it a *read token*, a password that can only read. Make it on
the site's computer, for the data folder the server uses. For the installed service:

```bash
sudo -u iron iron token add agent --data-dir /var/lib/iron
```

For a server you started by hand, name the same folder as in `iron server`:

```bash
iron token add agent --data-dir ~/farm-data
```

It prints the token once. The agent works on **another** computer, never on the site's:
there it could do whatever that computer's user can.

The site answers only its own computer until you open it to the network. This shows its
login page to everyone on that network, so do it on the control network or a VPN, never
on the internet. Say that the site's computer has the address `192.168.1.10`. A server
you started by hand gets one more option:

```bash
iron server --data-dir ~/farm-data --listen 192.168.1.10:4000
```

For the installed service type `sudo systemctl edit iron`, add these lines, and then
`sudo systemctl restart iron`:

```ini
[Service]
ExecStart=
ExecStart=/usr/bin/iron server --project /etc/iron/project --listen 192.168.1.10:4000
```

From then on every screen opens the site at `https://192.168.1.10:4000`; the old
address `http://127.0.0.1:4000` no longer answers.

The connection is encrypted with a certificate that the site makes once, for this
address. If the address changes, delete the folder `tls` in the data folder and restart.
Copy the file `tls/cert.pem` from its data folder (`/var/lib/iron` for the service, and
there it needs `sudo`) to the agent's computer as `~/site-cert.pem`.

On the agent's computer save the token in the file
`~/site-token`, close the file to others, and tell IRON where the site is, before you
start the agent in the same terminal:

```bash
chmod 600 ~/site-token
export IRON_SITE_URL=https://192.168.1.10:4000
export IRON_SITE_TOKEN_FILE=~/site-token
export IRON_SITE_CERT=~/site-cert.pem
iron site values --area tank
```

```text
age_s=38  quality=GOOD  tag=tank.pressure  unit=bar  value=2.5299999713897705
age_s=38  quality=GOOD  tag=tank.temperature  unit=°C  value=21.5
```

Use the address the server listens on: the certificate is good for that one.

With the same `--data-dir`, `iron token list` shows when the token was last used, and
`iron token revoke agent` ends it. `iron dev` on your own computer needs no token.

An agent in the cloud works on a copy of the repository. Install `iron` in its
setup, let it push a branch, and give it neither the site's network nor a token.
