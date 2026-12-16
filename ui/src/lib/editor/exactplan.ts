import { isLocalEdit, type Edit } from './model';
import { topmost } from './selection';
import { sourceAt } from './source';
import type { Doc, Planned } from './structure';
import { locate, replayed, undoOf } from './textedits';

function refusal(label: string): Planned {
  return { refused: `The ${label} could not be planned against the file as it is: read it again and retry.` };
}

function restoring(doc: Doc, after: string, paths: number[][]): Edit[] | null {
  const undo: Edit[] = [];
  let now = after;
  for (const path of paths) {
    const original = sourceAt(doc.source, path);
    const removal: Edit = { op: 'remove', element: path };
    const back = undoOf(now, [removal]);
    const add = back?.undo[0];
    if (!original || !back || add?.op !== 'add') return null;
    const put: Edit = { ...add, fragment: doc.text.slice(original.span.start, original.span.end) };
    const next = replayed(now, [removal, put]);
    if (next === null) return null;
    undo.push(removal, put);
    now = next;
  }
  return now === doc.text ? undo : null;
}

export function exactPlan(doc: Doc, label: string, edits: Edit[], select: number[][], note?: string): Planned {
  const done = undoOf(doc.text, edits);
  if (!done) return refusal(label);
  const extra = note === undefined ? {} : { note };
  if (replayed(done.after, done.undo) === doc.text) return { label, edits, undo: done.undo, select, expect: done.after, ...extra };
  if (!edits.every(isLocalEdit)) return refusal(label);
  const paths = edits.map((e) => locate(doc.text, e.element)?.path);
  if (paths.some((p) => p === undefined || p.length === 0)) return refusal(label);
  const undo = restoring(doc, done.after, topmost(paths as number[][]));
  return undo ? { label, edits, undo, select, expect: done.after, ...extra } : refusal(label);
}
