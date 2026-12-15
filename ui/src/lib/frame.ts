export type Schedule = (run: () => void) => void;

export class FrameBatch<K, V> {
  private pending = new Map<K, V>();
  private scheduled = false;
  private closed = false;

  constructor(
    private readonly flush: (changes: Map<K, V>) => void,
    private readonly schedule: Schedule = (run) => requestAnimationFrame(run),
  ) {}

  queue(key: K, value: V): void {
    this.pending.set(key, value);
    if (this.scheduled || this.closed) return;
    this.scheduled = true;
    this.schedule(() => this.run());
  }

  close(): void {
    this.closed = true;
    this.pending.clear();
  }

  private run(): void {
    this.scheduled = false;
    if (this.closed) return;
    const changes = this.pending;
    this.pending = new Map();
    this.flush(changes);
  }
}
