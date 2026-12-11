import type { Area } from './areas';
import { humanize } from './display';

export interface NavItem {
  screen: string;
  param: string;
  label: string;
}

export function navigation(areas: Area[]): NavItem[] {
  return [
    { screen: 'overview', param: '', label: 'Overview' },
    ...areas.map((area) => ({ screen: 'area', param: area.name, label: humanize(area.name) })),
    { screen: 'mimics', param: '', label: 'Mimics' },
    { screen: 'trends', param: '', label: 'Trends' },
    { screen: 'alarms', param: '', label: 'Alarms' },
    { screen: 'commands', param: '', label: 'Commands' },
  ];
}
