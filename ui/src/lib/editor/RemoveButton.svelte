<script lang="ts">
  import Icon from './Icon.svelte';

  let { what, editable, onremove }: { what: string; editable: boolean; onremove: () => void } = $props();
</script>

<button type="button" class="remove" disabled={!editable} onclick={onremove} aria-label="Remove {what}" title="Remove {what}, its companion attributes with it, in one request" data-testid="remove-effect"><Icon name="delete" /></button>

<style>
  .remove {
    display: inline-grid;
    place-items: center;
    width: 1.75rem;
    padding: 0;
    background: transparent;
    border-color: transparent;
  }
  .remove:hover:not(:disabled) {
    border-color: var(--line);
  }
</style>
