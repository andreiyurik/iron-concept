<script lang="ts">
  import type { Snippet } from 'svelte';
  import Button from './kit/Button.svelte';
  import { link } from './link.svelte';

  interface Props {
    label: string;
    testid: string;
    confirmTestid: string;
    cancelTestid?: string;
    busy: boolean;
    onconfirm: () => void;
    oncancel: () => void;
    children: Snippet;
  }

  let { label, testid, confirmTestid, cancelTestid, busy, onconfirm, oncancel, children }: Props = $props();
</script>

<div class="confirm" role="alertdialog" aria-label={label} data-testid={testid}>
  <p>{@render children()}</p>
  <Button variant="primary" onclick={onconfirm} disabled={busy || link.blind} testid={confirmTestid}>Confirm</Button>
  <Button onclick={oncancel} disabled={busy} testid={cancelTestid}>Cancel</Button>
</div>

<style>
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-2);
    padding: var(--space-3);
    border: 2px solid var(--text);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
  }
  p {
    flex-basis: 100%;
    margin-bottom: var(--space-1);
    font-size: var(--type-lead);
  }
</style>
