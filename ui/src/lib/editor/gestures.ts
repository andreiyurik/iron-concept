import { Rest } from './geometry';
import { key, same } from './model';

export interface DropHost {
  readonly editable: boolean;
  dragging: string | null;
  dropTarget: number[] | null;
  select(path: number[] | null): void;
  check(path: number[], tag: string): Promise<unknown>;
  bind(path: number[], tag: string): Promise<void>;
}

export const DRY_RUN_REST_MS = 250;

export class TagDrop {
  private readonly rest: Rest;

  constructor(
    private readonly target: DropHost,
    restMs = DRY_RUN_REST_MS,
  ) {
    this.rest = new Rest(restMs, (rested) => {
      const { dragging, dropTarget } = this.target;
      if (dragging && dropTarget && key(dropTarget) === rested) void this.target.check(dropTarget, dragging);
    });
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
