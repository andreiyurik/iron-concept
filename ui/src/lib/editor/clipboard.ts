import { union, type Box, type Offset, type Point } from './geometry';
import type { Clip } from './paste';

export type { Clip, Clipped } from './paste';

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

export function pastedOnce(clip: Clip, pointer: boolean): void {
  if (!pointer) clip.pastes++;
}
