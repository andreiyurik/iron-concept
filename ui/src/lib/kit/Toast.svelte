<script lang="ts">
  import type { Snippet } from 'svelte';
  import InlineNotice from './InlineNotice.svelte';
  import type { NoticeKind } from './types';

  interface Props {
    kind?: NoticeKind;
    title?: string;
    onclose: () => void;
    children: Snippet;
  }

  let { kind = 'info', title, onclose, children }: Props = $props();
</script>

<div class="toast">
  <InlineNotice {kind} {title} {onclose}>{@render children()}</InlineNotice>
</div>

<style>
  .toast {
    width: min(24rem, 100%);
    box-shadow: var(--shadow-raised);
  }
  .toast :global(.notice) {
    border-color: var(--line);
  }
</style>
