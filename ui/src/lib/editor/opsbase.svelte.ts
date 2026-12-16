import type { Change } from './core.svelte';
import type { Box, Matrix } from './geometry';
import { describeNode, nodeAt, type Node } from './model';
import { lockedNotice } from './selection';
import { rootSourceBox, sourceBoxes } from './sourcebox';
import type { EditorStore } from './store.svelte';
import { docOf, type Doc } from './structure';
import type { ViewState } from './view.svelte';

export class OpsBase {
  constructor(
    readonly store: EditorStore,
    readonly view: ViewState,
  ) {}

  protected get targets(): number[][] {
    return this.store.lockReport().paths;
  }

  lockedReason(): string | null {
    const { paths, skipped, name } = this.store.lockReport();
    return skipped > 0 && paths.length === 0 ? lockedNotice(skipped, 0, name) : null;
  }

  protected locks(): { why: string | null; after: (written: boolean) => void } {
    const why = this.lockedReason();
    if (why) this.store.notice = why;
    const { paths, skipped, name } = this.store.lockReport();
    return {
      why,
      after: (written) => {
        if (written && skipped > 0) this.store.notice = lockedNotice(skipped, paths.length, name);
      },
    };
  }

  protected guarded(build: (check: () => boolean) => Promise<boolean>): Promise<boolean> {
    let after: ((written: boolean) => void) | null = null;
    return build(() => {
      const locks = this.locks();
      after = locks.after;
      return locks.why === null;
    }).then((written) => {
      (after as ((written: boolean) => void) | null)?.(written);
      return written;
    });
  }

  protected writeEach(build: () => Change | null): Promise<boolean> {
    if (this.store.refusedWhy()) return Promise.resolve(false);
    return this.guarded((open) => this.store.writeAttributes(() => (open() ? build() : null)));
  }

  protected nodes(paths: number[][] = this.targets): Node[] {
    const root = this.store.root;
    return root ? paths.flatMap((p) => nodeAt(root, p) ?? []) : [];
  }

  protected toRoot(path: number[]): Matrix | null {
    return this.store.measures?.toRoot(path) ?? null;
  }

  protected boxes(paths: number[][]): Box[] | null {
    const root = this.store.root;
    const boxes = root ? sourceBoxes(root, paths) : null;
    if (!boxes && root) {
      const unreadable = this.nodes(paths).find((n) => rootSourceBox(root, n.path) === null);
      this.store.notice = `${unreadable ? describeNode(unreadable) : 'An element'} has no box that can be read from the file (a curved path, or a value that is not a plain number), so this is refused.`;
    }
    return boxes;
  }

  protected doc(): Doc | null {
    const root = this.store.root;
    return root ? docOf(root, this.store.text) : null;
  }

  protected named(paths: number[][]): string {
    return paths.length === 1 ? describeNode(this.nodes(paths)[0]) : `${paths.length} elements`;
  }
}
