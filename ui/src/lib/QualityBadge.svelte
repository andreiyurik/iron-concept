<script lang="ts">
  import Badge from './kit/Badge.svelte';
  import { qualityText } from './display';
  import type { TagInfo, TagState } from './types';

  let { state, tag, testid }: { state: TagState | null; tag: TagInfo | undefined; testid?: string } = $props();

  let quality = $derived(state ? state.quality : 'UNKNOWN');
</script>

{#if quality !== 'GOOD'}
  <Badge tone="fault" solid={quality === 'BAD'} dashed={quality === 'UNKNOWN'} {testid}>{qualityText(state, tag)}</Badge>
{/if}
