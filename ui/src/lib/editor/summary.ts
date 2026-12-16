import { bindings, flatten, type Node } from './model';
import { recognise } from './recognition';

const NOT_OBJECTS = new Set(['title', 'desc', 'defs', 'style', 'metadata']);

export interface PageSummary {
  objects: number;
  bound: number;
}

export function summarise(root: Node): PageSummary {
  const objects = root.children.filter((child) => !NOT_OBJECTS.has(child.name));
  const bound = objects.filter((object) => {
    const instance = recognise(object);
    return instance ? instance.slots.some((slot) => slot.bound !== null) : flatten(object).some((n) => bindings(n).length > 0);
  });
  return { objects: objects.length, bound: bound.length };
}
