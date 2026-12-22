# Dashboards (`config/dashboards/*.yaml`, optional)

Every area already has a screen with a card per tag; write a file only to
choose what is on it. A file named like an area replaces that area's screen,
any other name is a new screen. Widgets flow in the order written.

```yaml
title: Pump station
widgets:
  - { type: numeric, tag: station.tank_level }
  - { type: status, tag: pump_1.running, when_true: Running, when_false: Stopped }
  - { type: trend, tags: [station.tank_level, station.flow], span: 8h }   # 10m, 1h, 8h, 24h
  - { type: faceplate, area: pump_1 }                                    # that area's screen, in a panel
  - { type: mimic, mimic: pump_station }                                 # config/mimics/pump_station.svg
  - { type: command_button, command: pump_1.run, buttons: [{ value: true, label: Start }, { value: false, label: Stop }] }
  - { type: setpoint, command: boiler.setpoint }                         # any value within the limits
  - { type: alarm_panel, areas: [station] }                              # without areas: the whole site
  - { type: heading, text: Notes }
  - { type: text, text: "Call the shift lead before draining." }
```

`title` renames a widget; `width` is `quarter`, `third`, `half`,
`two_thirds`, or `full`. A type's `dashboard:` section, with `{instance}`,
gives every instance its screen. Buttons of one
command share one card, which shows the feedback tag's state in the words of a
`status` widget in the same list. A button only asks: the operator confirms and
the Command Service writes. Digits shown come from the tag's `deadband`, else
its `range`. `iron generate dashboard NAME` writes the
screen NAME has now as a file to edit; `iron edit` changes a widget by its
position: `iron edit set widgets.0.tag site.level --file config/dashboards/NAME.yaml`.
