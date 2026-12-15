import type { Connection } from '../live.svelte';

export type Gate = 'open' | 'wait' | 'refused';

export const EDITOR_NEEDS = 'The editor runs only under iron dev, for the engineer role or above.';

export function editorGate(role: string, dev: boolean, connection: Connection): Gate {
  if (role !== 'engineer' && role !== 'admin') return 'refused';
  if (dev) return 'open';
  return connection === 'connecting' ? 'wait' : 'refused';
}
