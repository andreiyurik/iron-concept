import type { Shape } from './create';
import type { Box, Point } from './geometry';
import { centred, fitView, panned, percent, revealed, stepScale, toPage, wheelScale, zoomAt, type Size, type View } from './zoom';

export const GRID_STEPS = [1, 2, 5, 10, 20, 50];
const PREFERENCES = 'iron.editor.grid';

interface GridPreference {
  visible: boolean;
  step: number;
}

function stored(): GridPreference {
  try {
    const value = JSON.parse(localStorage.getItem(PREFERENCES) ?? 'null') as Partial<GridPreference> | null;
    if (value && typeof value.visible === 'boolean' && GRID_STEPS.includes(value.step ?? 0)) return value as GridPreference;
  } catch {
    return { visible: true, step: 10 };
  }
  return { visible: true, step: 10 };
}

export class ViewState {
  room = $state.raw<Size>({ width: 0, height: 0 });
  page = $state.raw<Box>({ x: 0, y: 0, width: 16, height: 9 });
  fitted = $state(true);
  free = $state.raw<View>({ scale: 1, x: 0, y: 0 });
  grid = $state(stored().visible);
  step = $state(stored().step);
  spaceHeld = $state(false);
  tool = $state<Shape | null>(null);
  marks = $state(false);

  get current(): View {
    return this.fitted ? fitView(this.room, this.page) : this.free;
  }

  get scale(): number {
    return this.current.scale;
  }

  get readout(): string {
    return percent(this.scale);
  }

  get snapStep(): number | null {
    return this.grid ? this.step : null;
  }

  get nudgeStep(): number {
    return this.grid ? this.step : 1;
  }

  setRoom(room: Size): void {
    if (!this.fitted && this.room.width > 0) this.free = panned(this.free, (room.width - this.room.width) / 2, (room.height - this.room.height) / 2);
    this.room = room;
  }

  setPage(page: Box): void {
    const changed = page.x !== this.page.x || page.y !== this.page.y || page.width !== this.page.width || page.height !== this.page.height;
    this.page = page;
    if (changed) this.fit();
  }

  private place(view: View): void {
    this.free = view;
    this.fitted = false;
  }

  fit(): void {
    this.fitted = true;
  }

  actual(): void {
    this.place(centred(this.room, this.page, 1));
  }

  private centre(): Point {
    return { x: this.room.width / 2, y: this.room.height / 2 };
  }

  zoomBy(direction: 1 | -1, at: Point = this.centre()): void {
    this.place(zoomAt(this.current, stepScale(this.scale, direction), at));
  }

  wheel(deltaY: number, at: Point): void {
    this.place(zoomAt(this.current, wheelScale(this.scale, deltaY), at));
  }

  pinch(from: View, ratio: number, start: Point, at: Point): void {
    const zoomed = zoomAt(from, from.scale * ratio, start);
    this.place(panned(zoomed, at.x - start.x, at.y - start.y));
  }

  pan(dx: number, dy: number, from: View = this.current): void {
    if (dx === 0 && dy === 0) return;
    this.place(panned(from, dx, dy));
  }

  reveal(box: Box): void {
    const next = revealed(this.current, this.room, this.page, box);
    if (next.x !== this.current.x || next.y !== this.current.y) this.place(next);
  }

  toPage(at: Point): Point {
    return toPage(this.current, this.page, at);
  }

  visibleCentre(): Point {
    const at = this.toPage(this.centre());
    const { x, y, width, height } = this.page;
    return { x: Math.min(x + width, Math.max(x, at.x)), y: Math.min(y + height, Math.max(y, at.y)) };
  }

  toggleGrid(): void {
    this.grid = !this.grid;
    this.save();
  }

  setStep(step: number): void {
    this.step = step;
    this.save();
  }

  private save(): void {
    try {
      localStorage.setItem(PREFERENCES, JSON.stringify({ visible: this.grid, step: this.step }));
    } catch {
      return;
    }
  }
}
