# Notifications (`config/notifications.yaml`, optional)

Who hears about an alarm outside the UI. Without this file nothing is sent.

```yaml
recipients:
  shift_operator:
    telegram: 123456789        # a chat id; a group's is negative
policies:
  critical:                    # priority 1; then high, medium, low
    - notify: [shift_operator]
    - after: 5m                # still unacknowledged and active
      notify: [shift_operator]
liveness:
  notify: [shift_operator]     # an "IRON is running" message every 24h
```

Secrets never go here: the bot token is `IRON_TELEGRAM_TOKEN` and a
dead-man's-switch URL is `IRON_PING_URL`, both set in the environment; a
`token:` field is an error, and `iron server` refuses to start (IRON-E092)
when a Telegram recipient exists but the token is not set. `iron explain
--area AREA` shows who each alarm notifies and when. Whether delivery works
is in the system tags `_iron.server.notify.telegram.*`; ten minutes of
failure raise the priority-1 system alarm `delivery` on
`_iron.server.notify.telegram.failing`.
A nearly full data disk raises the priority-1 alarm `full` on
`_iron.server.historian.full`, notified like any priority-1 alarm: history
pauses, alarms and notifications do not.
