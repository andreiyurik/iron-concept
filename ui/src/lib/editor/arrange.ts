import { union, type Box, type Offset } from './geometry';

export type Edge = 'left' | 'centre' | 'right' | 'top' | 'middle' | 'bottom';
export type Axis = 'x' | 'y';

export function referenceOf(boxes: Box[], page: Box): { box: Box; name: 'selection' | 'page' } {
  return boxes.length > 1 ? { box: union(boxes) as Box, name: 'selection' } : { box: page, name: 'page' };
}

function place(edge: Edge, box: Box, reference: Box): Offset {
  switch (edge) {
    case 'left':
      return { dx: reference.x - box.x, dy: 0 };
    case 'centre':
      return { dx: reference.x + reference.width / 2 - (box.x + box.width / 2), dy: 0 };
    case 'right':
      return { dx: reference.x + reference.width - (box.x + box.width), dy: 0 };
    case 'top':
      return { dx: 0, dy: reference.y - box.y };
    case 'middle':
      return { dx: 0, dy: reference.y + reference.height / 2 - (box.y + box.height / 2) };
    case 'bottom':
      return { dx: 0, dy: reference.y + reference.height - (box.y + box.height) };
  }
}

export function alignOffsets(boxes: Box[], edge: Edge, reference: Box): Offset[] {
  return boxes.map((box) => place(edge, box, reference));
}

export function distributeOffsets(boxes: Box[], axis: Axis): Offset[] {
  const start = (b: Box) => (axis === 'x' ? b.x : b.y);
  const size = (b: Box) => (axis === 'x' ? b.width : b.height);
  const order = boxes.map((b, i) => i).sort((i, j) => start(boxes[i]) + size(boxes[i]) / 2 - (start(boxes[j]) + size(boxes[j]) / 2));
  const offsets: Offset[] = boxes.map(() => ({ dx: 0, dy: 0 }));
  if (boxes.length < 3) return offsets;
  const first = boxes[order[0]];
  const last = boxes[order[order.length - 1]];
  const total = order.reduce((n, i) => n + size(boxes[i]), 0);
  const gap = (start(last) + size(last) - start(first) - total) / (order.length - 1);
  let at = start(first);
  for (const i of order) {
    const by = at - start(boxes[i]);
    offsets[i] = axis === 'x' ? { dx: by, dy: 0 } : { dx: 0, dy: by };
    at += size(boxes[i]) + gap;
  }
  return offsets;
}
