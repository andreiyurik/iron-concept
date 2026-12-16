import type { Box, Point } from './geometry';

export interface View {
  scale: number;
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export const MIN_SCALE = 0.1;
export const MAX_SCALE = 16;
export const STEPS = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8, 12, 16];
export const FIT_MARGIN = 24;

export function clampScale(scale: number): number {
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));
}

export function fitView(room: Size, page: Box, margin = FIT_MARGIN): View {
  const width = Math.max(1, room.width - 2 * margin);
  const height = Math.max(1, room.height - 2 * margin);
  const scale = clampScale(Math.min(width / page.width, height / page.height));
  return centred(room, page, scale);
}

export function centred(room: Size, page: Box, scale: number): View {
  return { scale, x: Math.round((room.width - page.width * scale) / 2), y: Math.round((room.height - page.height * scale) / 2) };
}

export function toPage(view: View, page: Box, at: Point): Point {
  return { x: page.x + (at.x - view.x) / view.scale, y: page.y + (at.y - view.y) / view.scale };
}

export function toStage(view: View, page: Box, at: Point): Point {
  return { x: view.x + (at.x - page.x) * view.scale, y: view.y + (at.y - page.y) * view.scale };
}

export function zoomAt(view: View, scale: number, at: Point): View {
  const next = clampScale(scale);
  const k = next / view.scale;
  return { scale: next, x: Math.round(at.x - (at.x - view.x) * k), y: Math.round(at.y - (at.y - view.y) * k) };
}

export function stepScale(scale: number, direction: 1 | -1): number {
  const next = direction > 0 ? STEPS.find((s) => s > scale * 1.001) : [...STEPS].reverse().find((s) => s < scale * 0.999);
  return next ?? (direction > 0 ? MAX_SCALE : MIN_SCALE);
}

export function wheelScale(scale: number, deltaY: number): number {
  return clampScale(scale * Math.exp(-deltaY * 0.0015));
}

export function panned(view: View, dx: number, dy: number): View {
  return { ...view, x: Math.round(view.x + dx), y: Math.round(view.y + dy) };
}

export function revealed(view: View, room: Size, page: Box, box: Box, margin = FIT_MARGIN): View {
  const a = toStage(view, page, { x: box.x, y: box.y });
  const b = toStage(view, page, { x: box.x + box.width, y: box.y + box.height });
  const shift = (low: number, high: number, size: number) => {
    if (high - low > size - 2 * margin) return size / 2 - (low + high) / 2;
    if (low < margin) return margin - low;
    if (high > size - margin) return size - margin - high;
    return 0;
  };
  return panned(view, shift(a.x, b.x, room.width), shift(a.y, b.y, room.height));
}

export function percent(scale: number): string {
  return `${Math.round(scale * 100)} %`;
}
