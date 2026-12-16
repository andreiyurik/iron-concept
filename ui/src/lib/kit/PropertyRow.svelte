<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    label: string;
    hint?: string;
    children: Snippet<[string]>;
  }

  let { label, hint, children }: Props = $props();

  const controlId = $props.id();
</script>

<div class="row">
  <label for={controlId} title={hint}>{label}</label>
  <div class="control">{@render children(controlId)}</div>
</div>

<style>
  .row {
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    align-items: center;
    min-height: calc(var(--control-sm) + var(--space-1));
    padding: var(--space-0) 0;
  }
  .row:hover {
    background: var(--hover);
  }
  label {
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .control {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-2);
    min-width: 0;
  }
  .control :global(.k-field) {
    flex: 1;
  }
</style>
