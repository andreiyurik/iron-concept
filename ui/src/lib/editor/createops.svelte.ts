import { instantiate } from '../symbols/instantiate';
import { sourceOf } from '../symbols/library';
import type { SymbolSpec } from '../symbols/manifest';
import type { CommandDefinition, TagInfo } from '../types';
import { defaultCommandValue } from './bindings';
import { commandButton, layoutOf, onTop, SHAPE_DEFAULT, shapeElement, snapped, tagElement, type Made, type Shape } from './create';
import { exactPlan } from './exactplan';
import type { Box, Point } from './geometry';
import { freeInstanceId } from './instances';
import { OpsBase } from './opsbase.svelte';
import { reindented, sourceTree } from './source';
import type { Doc } from './structure';

export class CreateOps extends OpsBase {
  private below: { at: Point; hash: string | null } | null = null;

  private place(at: Point | null): Point {
    const next = at === null && this.below?.hash === this.store.hash ? this.below.at : null;
    return snapped(at ?? next ?? this.view.visibleCentre(), this.view.nudgeStep);
  }

  private create(target: string, make: (doc: Doc) => (Made & { at: Point }) | null): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    let placed: (Made & { at: Point }) | null = null;
    return this.store
      .apply(
        () => {
          const doc = this.doc();
          placed = doc ? make(doc) : null;
          if (!doc || !placed) return null;
          const index = onTop(doc);
          return exactPlan(doc, `creation of ${placed.what}${target}`, [{ op: 'add', parent: [], index, fragment: placed.fragment }], [[index]]);
        },
        { target: [], field: 'create' },
      )
      .then((written) => {
        const last = placed as (Made & { at: Point }) | null;
        this.below = written && last && last.height > 0 ? { at: { x: last.at.x, y: last.at.y + last.height }, hash: this.store.hash } : null;
        return written;
      });
  }

  private inside(point: Point, made: (at: Point) => Made): Made & { at: Point } {
    const first = made(point);
    const { x, y, width, height } = this.view.page;
    const step = this.view.nudgeStep;
    const fit = { x: Math.max(x, Math.min(point.x, Math.floor((x + width - first.width) / step) * step)), y: Math.max(y, Math.min(point.y, Math.floor((y + height - first.height) / step) * step)) };
    return fit.x === point.x && fit.y === point.y ? { ...first, at: point } : { ...made(fit), at: fit };
  }

  fromTag(tag: TagInfo, at: Point | null): Promise<boolean> {
    const point = this.place(at);
    return this.create(` for ${tag.path}`, (doc) => this.inside(point, (p) => tagElement(tag, p, layoutOf(doc, this.view.nudgeStep))));
  }

  button(command: CommandDefinition, at: Point | null): Promise<boolean> {
    const point = this.place(at);
    return this.create('', (doc) => this.inside(point, (p) => commandButton(command, defaultCommandValue(command), p, layoutOf(doc, this.view.nudgeStep))));
  }

  symbol(spec: SymbolSpec, at: Point | null): Promise<boolean> {
    const step = this.view.nudgeStep;
    const centre = at ?? this.view.visibleCentre();
    const point = snapped({ x: centre.x - spec.size.width / 2, y: centre.y - spec.size.height / 2 }, step);
    const source = sourceOf(spec);
    return this.create('', (doc) => {
      const layout = layoutOf(doc, step);
      const id = freeInstanceId(spec, source, layout.taken);
      const made = (p: Point): Made => {
        const fragment = instantiate(spec, source, { id, x: p.x, y: p.y }, layout.taken).fragment;
        const tree = sourceTree(fragment);
        return { fragment: tree ? reindented(fragment, tree, '', layout.outer).trimStart() : fragment, id, what: `${spec.name} #${id}`, width: spec.size.width, height: spec.size.height };
      };
      return this.inside(point, made);
    });
  }

  shape(shape: Shape, drawn: { from: Point; to: Point; dragged: boolean } | null): Promise<boolean> {
    const step = this.view.nudgeStep;
    const from = drawn ? snapped(drawn.from, step) : this.place(null);
    const size = SHAPE_DEFAULT[shape];
    const to = drawn?.dragged ? snapped(drawn.to, step) : { x: from.x + size.width, y: from.y + size.height };
    const box: Box = { x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), width: Math.abs(to.x - from.x), height: Math.abs(to.y - from.y) };
    if (shape !== 'text' && shape !== 'line' && (box.width === 0 || box.height === 0)) {
      this.store.notice = `A ${shape === 'rect' ? 'rectangle' : 'ellipse'} needs a width and a height: drag across, not along one edge.`;
      return Promise.resolve(false);
    }
    if (shape === 'line' && from.x === to.x && from.y === to.y) {
      this.store.notice = 'A line needs two different ends: drag across, not a click in one place.';
      return Promise.resolve(false);
    }
    return this.create('', (doc) => ({ ...shapeElement(shape, box, layoutOf(doc, step), from, to), at: from }));
  }
}
