import type { EditorStore } from './store.svelte';

export function diagnosticCount(store: EditorStore): number {
  return store.phase === 'invalid' ? store.invalid.length : store.refusals.length;
}

export function diagnosticsSummary(store: EditorStore): string {
  if (store.phase === 'invalid') return `${store.invalid.length} in ${store.file}`;
  const n = store.refusals.length;
  return n === 0 ? 'No diagnostics' : `${n} refused ${n === 1 ? 'edit' : 'edits'}`;
}
