import { Drag, Rest, type Point } from './geometry';
import { key, same } from './model';

export interface Target {
  readonly selected: number[] | null;
  readonly offset: { path: number[]; dx: number; dy: number } | null;
  readonly editable: boolean;
  dragging: string | null;
  dropTarget: number[] | null;
  select(path: number[] | null): void;
  deselect(): void;
  drag(path: number[], dx: number, dy: number): void;
  commitMove(): Promise<void>;
  nudge(dx: number, dy: number): void;
  check(path: number[], tag: string): Promise<unknown>;
  bind(path: number[], tag: string): Promise<void>;
}

export const DRY_RUN_REST_MS = 250;

const ARROWS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

export class Gestures {
  private current: Drag | null = null;
  private readonly rest: Rest;

  constructor(
    private readonly target: Target,
    restMs = DRY_RUN_REST_MS,
  ) {
    this.rest = new Rest(restMs, (rested) => {
      const { dragging, dropTarget } = this.target;
      if (dragging && dropTarget && key(dropTarget) === rested) void this.target.check(dropTarget, dragging);
    });
  }

  get active(): boolean {
    return this.current !== null;
  }

  get path(): number[] | null {
    return this.current?.path ?? null;
  }

  press(path: number[] | null, pointer: number, at: Point, canMove: boolean): boolean {
    if (this.current) {
      this.cancel();
      return false;
    }
    if (!path) {
      this.target.deselect();
      return false;
    }
    this.target.select(path);
    if (!canMove || !this.target.editable) return false;
    const held = this.target.offset;
    const base = held && same(held.path, path) ? { dx: held.dx, dy: held.dy } : { dx: 0, dy: 0 };
    this.current = new Drag(path, pointer, at, base);
    return true;
  }

  move(pointer: number, at: Point, lockAxis: boolean): void {
    const drag = this.current;
    if (!drag || pointer !== drag.pointer) return;
    const { dx, dy } = drag.offset(at, lockAxis);
    this.target.drag(drag.path, dx, dy);
  }

  release(pointer: number): void {
    const drag = this.current;
    if (!drag || pointer !== drag.pointer) return;
    this.current = null;
    if (drag.moved) void this.target.commitMove();
  }

  cancel(): boolean {
    const drag = this.current;
    if (!drag) return false;
    this.current = null;
    this.target.drag(drag.path, drag.base.dx, drag.base.dy);
    return true;
  }

  arrow(name: string, tenfold: boolean): boolean {
    const step = ARROWS[name];
    if (!step || !this.target.selected || this.current) return false;
    const by = tenfold ? 10 : 1;
    this.target.nudge(step[0] * by, step[1] * by);
    return true;
  }

  over(path: number[] | null): boolean {
    if (!this.target.dragging || !this.target.editable) return false;
    if (!same(path, this.target.dropTarget)) {
      this.target.dropTarget = path;
      this.rest.over(path ? key(path) : null);
    }
    return path !== null;
  }

  leave(): void {
    this.rest.clear();
    this.target.dropTarget = null;
  }

  drop(): void {
    const { dragging, dropTarget } = this.target;
    this.leave();
    this.target.dragging = null;
    if (!dragging || !dropTarget) return;
    this.target.select(dropTarget);
    void this.target.bind(dropTarget, dragging);
  }
}
