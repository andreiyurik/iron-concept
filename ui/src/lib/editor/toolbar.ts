import type { Action } from './actions.svelte';
import type { EditorStore } from './store.svelte';

export function press(store: EditorStore, action: Action | undefined): void {
  if (!action) return;
  const why = action.why();
  if (why) store.notice = `${action.label}: ${why}`;
  else action.run(null);
}
