import { alignOffsets, distributeOffsets, referenceOf, type Axis, type Edge } from './arrange';
import { boxThrough, invert, through, union, type Box, type Offset, type Point } from './geometry';
import { addressOf, describeNode, moveEdits, nodeAt, type AttributeEdit } from './model';
import { number } from './numbers';
import { OpsBase } from './opsbase.svelte';
import type { Grip } from './pointer';
import { cannotResize, forcedProportional, lineEndEdits, lineEnds, ownBox, resizedBox, scaleEdits } from './resize';

export interface Preview {
  paths: number[][];
  edits: AttributeEdit[];
  box: Box;
  label: string;
  hash: string | null;
}

export class GeometryOps extends OpsBase {
  preview = $state.raw<Preview | null>(null);

  private shiftEach(label: string, offsetsOf: (paths: number[][]) => Offset[] | null): void {
    void this.writeEach(() => {
      const root = this.store.root;
      const paths = this.targets;
      const offsets = offsetsOf(paths);
      if (!root || !offsets || paths.length === 0) return null;
      const edits = paths.flatMap((p, i) => {
        const node = nodeAt(root, p);
        return node ? moveEdits(node, this.store.inParent(p, offsets[i])) : [];
      });
      if (edits.length === 0) this.store.notice = `Nothing moved: the ${label} is already so.`;
      return { label: `${label} of ${this.named(paths)}`, target: paths[0], edits };
    });
  }

  reference(): string {
    return this.targets.length > 1 ? 'to selection' : 'to page';
  }

  align(edge: Edge): void {
    this.shiftEach(`alignment ${edge} to the ${this.targets.length > 1 ? 'selection' : 'page'}`, (paths) => {
      const boxes = this.boxes(paths);
      return boxes ? alignOffsets(boxes, edge, referenceOf(boxes, this.view.page).box) : null;
    });
  }

  distribute(axis: Axis): void {
    this.shiftEach(`distribution ${axis === 'x' ? 'across' : 'down'}`, (paths) => {
      const boxes = this.boxes(paths);
      return boxes && paths.length >= 3 ? distributeOffsets(boxes, axis) : null;
    });
  }

  moveBoxTo(axis: 'x' | 'y', value: number): void {
    this.shiftEach('move', (paths) => {
      const box = union(this.boxes(paths) ?? []);
      if (!box) return null;
      const by = value - (axis === 'x' ? box.x : box.y);
      return paths.map(() => (axis === 'x' ? { dx: by, dy: 0 } : { dx: 0, dy: by }));
    });
  }

  whyNoResize(): string | null {
    const locked = this.lockedReason();
    if (locked) return locked;
    const nodes = this.nodes();
    if (nodes.length === 0) return 'Select an element to resize.';
    for (const node of nodes) {
      const why = cannotResize(node, this.toRoot(node.path));
      if (why) return nodes.length === 1 ? why : `${describeNode(node)}: ${why}`;
    }
    return null;
  }

  frame(): Box | null {
    if (this.whyNoResize()) return null;
    const boxes = this.nodes().map((n) => {
      const own = ownBox(n);
      const m = this.toRoot(n.path);
      return own && m ? boxThrough(m, own) : null;
    });
    return boxes.every((b): b is Box => b !== null) ? union(boxes) : null;
  }

  resizeStart(): Box | null {
    return this.frame();
  }

  private sized(grip: Grip, from: Box, point: Point, proportional: boolean, fromCentre: boolean): Preview | null {
    const nodes = this.nodes();
    if (nodes.length === 0) return null;
    if (grip.kind === 'end') {
      const node = nodes[0];
      const m = this.toRoot(node.path);
      const back = m ? invert(m) : null;
      const ends = lineEnds(node);
      if (!m || !back || !ends) return null;
      const other = through(m, ends[grip.end === 1 ? 1 : 0]);
      const at = proportional ? angled(other, point) : point;
      const box = { x: Math.min(other.x, at.x), y: Math.min(other.y, at.y), width: Math.abs(at.x - other.x), height: Math.abs(at.y - other.y) };
      return { paths: [node.path], edits: lineEndEdits(node, grip.end, through(back, at)), box, label: `resize of ${describeNode(node)}`, hash: this.store.hash };
    }
    const min = this.view.snapStep ?? 1;
    const to = resizedBox(from, grip.handle, point, { proportional: proportional || forcedProportional(nodes), fromCentre, min });
    const edits = nodes.flatMap((n) => {
      const m = this.toRoot(n.path);
      return m ? scaleEdits(n, m, from, to) : [];
    });
    return { paths: nodes.map((n) => n.path), edits, box: to, label: `resize of ${this.named(nodes.map((n) => n.path))}`, hash: this.store.hash };
  }

  resizeTo(grip: Grip, from: Box | null, point: Point, proportional: boolean, fromCentre: boolean): void {
    this.preview = from ? this.sized(grip, from, point, proportional, fromCentre) : null;
  }

  resizeEnd(commit: boolean): void {
    const preview = this.preview;
    if (!commit || !preview || preview.edits.length === 0) {
      this.preview = null;
      return;
    }
    void this.writeEach(() => {
      if (this.store.hash !== preview.hash) {
        this.store.notice = `The ${preview.label} was not written: the mimic changed while it was dragged.`;
        return null;
      }
      return { label: preview.label, target: preview.paths[0], edits: preview.edits };
    }).finally(() => {
      if (this.preview === preview) this.preview = null;
    });
  }

  resizeByKey(dx: number, dy: number): void {
    void this.writeEach(() => {
      const why = this.whyNoResize();
      if (why) {
        this.store.notice = why;
        return null;
      }
      const from = this.frame();
      const sized = from && this.sized({ kind: 'box', handle: dx !== 0 ? 'e' : 's' }, from, { x: from.x + from.width + dx, y: from.y + from.height + dy }, false, false);
      if (!sized) return null;
      if (sized.edits.length === 0) this.store.notice = `Not resized: ${sized.label.replace('resize of ', '')} is already at its smallest, one grid step.`;
      return { label: sized.label, target: sized.paths[0], edits: sized.edits };
    });
  }

  fieldEdits(name: string, value: number): AttributeEdit[] {
    return this.nodes().flatMap((n) => {
      const text = number(value);
      return n.attributes[name] === text ? [] : [{ op: 'set' as const, element: addressOf(n), attribute: name, value: text }];
    });
  }

  setField(name: string, value: number): void {
    void this.writeEach(() => {
      const nodes = this.nodes();
      return nodes.length > 0 ? { label: `${name} of ${this.named(nodes.map((n) => n.path))}`, target: nodes[0].path, edits: this.fieldEdits(name, value) } : null;
    });
  }
}

function angled(from: Point, to: Point): Point {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const length = Math.hypot(dx, dy);
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  return { x: from.x + Math.round(Math.cos(angle) * length * 1000) / 1000, y: from.y + Math.round(Math.sin(angle) * length * 1000) / 1000 };
}
