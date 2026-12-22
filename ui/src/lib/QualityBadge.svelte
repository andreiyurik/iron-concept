<script lang="ts">
  import Badge from './kit/Badge.svelte';
  import type { TagState } from './types';

  let { state, testid }: { state: TagState | null; testid?: string } = $props();

  let quality = $derived(state ? state.quality : 'UNKNOWN');
</script>

{#if quality !== 'GOOD'}
  <Badge tone="fault" solid={quality === 'BAD'} dashed={quality === 'UNKNOWN'} {testid}>{quality}</Badge>
{/if}
