<script lang="ts">
  import IconButton from '../kit/IconButton.svelte';

  let { label, text, testid }: { label: string; text: string; testid?: string } = $props();
</script>

<span class="hint" data-testid={testid}><IconButton icon="help" size="sm" {label} hint={text} /></span>

<style>
  .hint {
    display: inline-flex;
    color: var(--muted);
  }
</style>
