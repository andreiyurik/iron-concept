import { areaOfTag, humanize, tagLabel, titled } from './display';
import type { Dashboard } from './types';

class Titles {
  private given = $state.raw<ReadonlyMap<string, string>>(new Map());

  read(dashboards: Dashboard[]): void {
    this.given = new Map(dashboards.map((d) => [d.name, titled(d.name, d.title)]));
  }

  of(screen: string): string {
    return this.given.get(screen) ?? humanize(screen);
  }
}

export const titles = new Titles();

export function commandLabel(command: string): string {
  return `${titles.of(areaOfTag(command))} · ${tagLabel(command)}`;
}
