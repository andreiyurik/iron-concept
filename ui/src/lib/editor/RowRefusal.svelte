<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import type { Refusal } from './store.svelte';

  let { refusal }: { refusal: Refusal | undefined } = $props();
</script>

{#if refusal}
  <div class="banner refusal" role="alert" data-testid="inspector-refusal" data-field={refusal.field ?? ''}>
    <p class="title"><code class="fault-text">{refusal.diagnostics[0]?.code ?? 'refused'}</code> <span class="fault-text">not applied</span></p>
    <p class="muted">the {refusal.label}</p>
    {#each refusal.diagnostics as d, i (i)}
      <DiagnosticText {d} compact />
    {:else}
      <p>{refusal.message}</p>
    {/each}
  </div>
{/if}

<style>
  .refusal {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-top: var(--space-2);
    font-size: var(--text-sm);
  }
</style>
