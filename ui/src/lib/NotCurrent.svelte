<script lang="ts">
  import { dateTime } from './display';
  import Badge from './kit/Badge.svelte';
  import { link } from './link.svelte';
</script>

{#if link.blind && link.lastKnown !== null}<Badge tone="fault" testid="not-current">NOT CURRENT · {dateTime(link.lastKnown, Date.now())}</Badge>{/if}
