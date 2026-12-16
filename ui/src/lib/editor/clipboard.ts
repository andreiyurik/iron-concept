import { boxThrough, invert, union, type Box, type Matrix, type Offset, type Point } from './geometry';
import type { Node } from './model';
import type { Pasted } from './structure';

export interface Clipped {
  fragment: string;
  node: Node;
  box: Box;
  parent: Matrix;
}

export interface Clip {
  mimic: string;
  items: Clipped[];
  pastes: number;
}

let held: Clip | null = null;

export function hold(clip: Omit<Clip, 'pastes'>): void {
  held = { ...clip, pastes: 0 };
}

export function clipboard(): Clip | null {
  return held;
}

export function placement(clip: Clip, into: string, step: number, pointer: Point | null): Offset {
  const box = union(clip.items.map((i) => i.box)) as Box;
  if (pointer) {
    const dx = pointer.x - (box.x + box.width / 2);
    const dy = pointer.y - (box.y + box.height / 2);
    return step > 1 ? { dx: Math.round(dx / step) * step, dy: Math.round(dy / step) * step } : { dx: Math.round(dx), dy: Math.round(dy) };
  }
  const n = clip.mimic === into ? clip.pastes + 1 : clip.pastes;
  return { dx: n * step, dy: n * step };
}

export function pasted(clip: Clip, by: Offset): Pasted[] {
  return clip.items.map((item) => {
    const back = invert(item.parent);
    const local = back ? boxThrough(back, item.box) : item.box;
    return { fragment: item.fragment, node: item.node, offset: { dx: item.box.x + by.dx - local.x, dy: item.box.y + by.dy - local.y } };
  });
}

export function pastedOnce(clip: Clip, pointer: boolean): void {
  if (!pointer) clip.pastes++;
}
