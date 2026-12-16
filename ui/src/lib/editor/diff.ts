export type LineKind = 'same' | 'removed' | 'added';

export interface DiffLine {
  kind: LineKind;
  text: string;
  before: number | null;
  after: number | null;
}

export interface Hunk {
  lines: DiffLine[];
}

export interface Diff {
  hunks: Hunk[];
  added: number;
  removed: number;
}

const MOST_CELLS = 4_000_000;

function lines(text: string): string[] {
  const split = text.split('\n');
  if (split.at(-1) === '') split.pop();
  return split;
}

function middle(a: string[], b: string[]): LineKind[] {
  if (a.length * b.length > MOST_CELLS) return [...a.map((): LineKind => 'removed'), ...b.map((): LineKind => 'added')];
  const width = b.length + 1;
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      table[i * width + j] = a[i] === b[j] ? table[(i + 1) * width + j + 1] + 1 : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
  const out: LineKind[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      out.push('same');
      i++;
      j++;
    } else if (table[(i + 1) * width + j] >= table[i * width + j + 1]) {
      out.push('removed');
      i++;
    } else {
      out.push('added');
      j++;
    }
  }
  while (i++ < a.length) out.push('removed');
  while (j++ < b.length) out.push('added');
  return out;
}

export function lineDiff(before: string, after: string, context = 2): Diff {
  const a = lines(before);
  const b = lines(after);
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const kinds: LineKind[] = [
    ...Array<LineKind>(head).fill('same'),
    ...middle(a.slice(head, a.length - tail), b.slice(head, b.length - tail)),
    ...Array<LineKind>(tail).fill('same'),
  ];
  const all: DiffLine[] = [];
  let i = 0;
  let j = 0;
  for (const kind of kinds) {
    if (kind === 'same') all.push({ kind, text: a[i], before: ++i, after: ++j });
    else if (kind === 'removed') all.push({ kind, text: a[i], before: ++i, after: null });
    else all.push({ kind, text: b[j], before: null, after: ++j });
  }
  const near = all.map((_, k) => all.slice(Math.max(0, k - context), k + context + 1).some((l) => l.kind !== 'same'));
  const hunks: Hunk[] = [];
  let open: Hunk | null = null;
  all.forEach((line, k) => {
    if (!near[k]) {
      open = null;
      return;
    }
    if (!open) {
      open = { lines: [] };
      hunks.push(open);
    }
    open.lines.push(line);
  });
  return { hunks, added: all.filter((l) => l.kind === 'added').length, removed: all.filter((l) => l.kind === 'removed').length };
}
