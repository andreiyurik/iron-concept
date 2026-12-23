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
   the file does nothing.
3. Run these in *CI*, the service's automatic checks. Install `iron` there
   [as on your computer](first-project.md#1-install), and check out the full
   history, not only the last commit:

```bash
iron validate
iron test --sim
iron review origin/main...HEAD --check
```

The last one fails when the branch can move equipment. Do not make it pass: it is
the signal to read that change with care and to merge it on purpose. So do not
make it a required check, or nobody can merge.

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

It prints the token once. Save it in the file `~/site-token` on the agent's computer,
then close the file to others and tell IRON where the site is, before you start the
agent in the same terminal:

```bash
chmod 600 ~/site-token
export IRON_SITE_URL=http://127.0.0.1:4000
export IRON_SITE_TOKEN_FILE=~/site-token
iron site values --area tank
```

```text
age_s=38  quality=GOOD  tag=tank.pressure  unit=bar  value=2.5299999713897705
age_s=38  quality=GOOD  tag=tank.temperature  unit=°C  value=21.5
```

`IRON_SITE_URL` is the address you open the site with in a browser. From another
computer it starts with `https://`. If the site made its own certificate, copy
`tls/cert.pem` from its data folder and name the copy in `IRON_SITE_CERT`.

With the same `--data-dir`, `iron token list` shows when the token was last used, and
`iron token revoke agent` ends it. `iron dev` on your own computer needs no token.

An agent in the cloud works on a copy of the repository. Install `iron` in its
setup, let it push a branch, and give it neither the site's network nor a token.
