import type { CommandDefinition, TagInfo } from '../types';
import { defaultCommandValue } from './bindings';
import { commandButton, layoutOf, onTop, SHAPE_DEFAULT, shapeElement, snapped, tagElement, type Made, type Shape } from './create';
import { exactPlan } from './exactplan';
import type { Box, Point } from './geometry';
import { OpsBase } from './opsbase.svelte';
import type { Doc } from './structure';

export class CreateOps extends OpsBase {
  private place(at: Point | null): Point {
    return snapped(at ?? this.view.visibleCentre(), this.view.nudgeStep);
  }

  private create(target: string, make: (doc: Doc) => Made | null): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.store.apply(
      () => {
        const doc = this.doc();
        const made = doc ? make(doc) : null;
        if (!doc || !made) return null;
        const index = onTop(doc);
        return exactPlan(doc, `creation of ${made.what}${target}`, [{ op: 'add', parent: [], index, fragment: made.fragment }], [[index]]);
      },
      { target: [], field: 'create' },
    );
  }

  fromTag(tag: TagInfo, at: Point | null): Promise<boolean> {
    const point = this.place(at);
    return this.create(` for ${tag.path}`, (doc) => tagElement(tag, point, layoutOf(doc, this.view.nudgeStep)));
  }

  button(command: CommandDefinition, at: Point | null): Promise<boolean> {
    const point = this.place(at);
    return this.create('', (doc) => commandButton(command, defaultCommandValue(command), point, layoutOf(doc, this.view.nudgeStep)));
  }

  shape(shape: Shape, drawn: { from: Point; to: Point } | null): Promise<boolean> {
    const step = this.view.nudgeStep;
    const from = drawn ? snapped(drawn.from, step) : this.place(null);
    const size = SHAPE_DEFAULT[shape];
    const to = drawn && (drawn.from.x !== drawn.to.x || drawn.from.y !== drawn.to.y) ? snapped(drawn.to, step) : { x: from.x + size.width, y: from.y + size.height };
    const box: Box = { x: Math.min(from.x, to.x), y: Math.min(from.y, to.y), width: Math.abs(to.x - from.x), height: Math.abs(to.y - from.y) };
    if (shape !== 'text' && shape !== 'line' && (box.width === 0 || box.height === 0)) {
      this.store.notice = `A ${shape === 'rect' ? 'rectangle' : 'ellipse'} needs a width and a height: drag across, not along one edge.`;
      return Promise.resolve(false);
    }
    return this.create('', (doc) => shapeElement(shape, box, layoutOf(doc, step), from, to));
  }
}
