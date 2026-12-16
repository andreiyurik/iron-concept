<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import InlineNotice from '../kit/InlineNotice.svelte';
  import type { Refusal } from './store.svelte';

  let { refusal }: { refusal: Refusal | undefined } = $props();
</script>

{#if refusal}
  <div class="refusal" data-testid="inspector-refusal" data-field={refusal.field ?? ''}>
    <InlineNotice kind="error" title="{refusal.diagnostics[0]?.code ?? 'refused'} not applied">
      <span class="what">The {refusal.label}</span>
      {#each refusal.diagnostics as d, i (i)}
        <DiagnosticText {d} compact />
      {:else}
        {refusal.message}
      {/each}
    </InlineNotice>
  </div>
{/if}

<style>
  .refusal {
    margin: var(--space-2) 0;
  }
  .what {
    display: block;
    color: var(--muted);
  }
</style>
