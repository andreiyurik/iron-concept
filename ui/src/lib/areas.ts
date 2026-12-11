import type { TagInfo } from './types';

export interface Group {
  name: string;
  tags: TagInfo[];
}

export interface Area {
  name: string;
  tags: TagInfo[];
  groups: Group[];
}

function objectOf(path: string): string {
  return path.split('.').slice(1, -1).join('.');
}

export function areasOf(tags: TagInfo[]): Area[] {
  const byArea = new Map<string, TagInfo[]>();
  for (const tag of tags) byArea.set(tag.area, [...(byArea.get(tag.area) ?? []), tag]);
  return [...byArea].map(([name, areaTags]) => {
    const byObject = new Map<string, TagInfo[]>();
    for (const tag of areaTags) byObject.set(objectOf(tag.path), [...(byObject.get(objectOf(tag.path)) ?? []), tag]);
    return { name, tags: areaTags, groups: [...byObject].map(([group, groupTags]) => ({ name: group, tags: groupTags })) };
  });
}
