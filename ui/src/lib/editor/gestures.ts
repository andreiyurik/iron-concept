import { Rest, type Point } from './geometry';
import { key, same } from './model';

export interface DropHost {
  readonly editable: boolean;
  dragging: string | null;
  draggingCommand: string | null;
  dropTarget: number[] | null;
  dropAt: Point | null;
  select(path: number[] | null): void;
  check(path: number[], tag: string): Promise<unknown>;
  bind(path: number[], tag: string): Promise<void>;
  bindCommand(path: number[], command: string): void;
  createAt(at: Point, tag: string | null, command: string | null): void;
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

  over(path: number[] | null, at: Point | null = null): boolean {
    const { dragging, draggingCommand } = this.target;
    if ((!dragging && !draggingCommand) || !this.target.editable) return false;
    this.target.dropAt = path ? null : at;
    if (!same(path, this.target.dropTarget)) {
      this.target.dropTarget = path;
      this.rest.over(path ? key(path) : null);
    }
    return path !== null || at !== null;
  }

  leave(): void {
    this.rest.clear();
    this.target.dropTarget = null;
    this.target.dropAt = null;
  }

  drop(): void {
    const { dragging, draggingCommand, dropTarget, dropAt } = this.target;
    this.leave();
    this.target.dragging = null;
    this.target.draggingCommand = null;
    if (dropTarget) {
      this.target.select(dropTarget);
      if (dragging) void this.target.bind(dropTarget, dragging);
      else if (draggingCommand) this.target.bindCommand(dropTarget, draggingCommand);
    } else if (dropAt) this.target.createAt(dropAt, dragging, draggingCommand);
  }
}
