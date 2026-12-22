import type { Area } from './areas';
import type { Dashboard } from './types';
import { humanize } from './display';

export interface NavItem {
  screen: string;
  param: string;
  label: string;
}

export function navigation(areas: Area[], dashboards: Dashboard[]): NavItem[] {
  return [
    { screen: 'overview', param: '', label: 'Overview' },
    ...dashboards
      .filter((d) => !areas.some((area) => area.name === d.name))
      .map((d) => ({ screen: 'dashboard', param: d.name, label: d.title ?? humanize(d.name) })),
    ...areas.map((area) => ({ screen: 'area', param: area.name, label: humanize(area.name) })),
    { screen: 'mimics', param: '', label: 'Mimics' },
    { screen: 'trends', param: '', label: 'Trends' },
    { screen: 'alarms', param: '', label: 'Alarms' },
    { screen: 'commands', param: '', label: 'Commands' },
  ];
}
