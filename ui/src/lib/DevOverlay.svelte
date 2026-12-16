<script lang="ts">
  import Icon from './kit/Icon.svelte';
  import DiagnosticText from './DiagnosticText.svelte';
  import type { DevStatus } from './types';

  let { dev }: { dev: DevStatus } = $props();

  let errors = $derived(dev.diagnostics.filter((d) => d.severity === 'error').length);
</script>

<aside class="overlay" role="alert" aria-labelledby="dev-overlay-heading" data-testid="dev-overlay">
  <h2 id="dev-overlay-heading">
    <Icon name="error-filled" size="sm" />
    {#if dev.status === 'invalid'}
      Not applied: {errors} {errors === 1 ? 'error' : 'errors'} in the configuration
    {:else}
      Not applied
    {/if}
  </h2>
  <p class="keeps">
    The site keeps running configuration {dev.generation}, the last one that validated. Save a fixed file and this
    panel clears.
  </p>
  {#if dev.message}<p class="message" data-testid="dev-message">{dev.message}</p>{/if}
  <ol>
    {#each dev.diagnostics as d, i (i)}
      <li class={d.severity} data-testid="diagnostic-{d.code}">
        <DiagnosticText {d} />
      </li>
    {/each}
  </ol>
</aside>

<style>
  .overlay {
    max-height: 50vh;
    overflow-y: auto;
    padding: var(--space-3);
    border-bottom: 2px solid var(--fault);
    background: var(--surface);
    box-shadow: var(--shadow);
  }
  h2 {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-1);
    color: var(--fault);
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }
  .keeps,
  .message {
    margin-bottom: var(--space-2);
    color: var(--muted);
    font-size: var(--type-body);
  }
  .message {
    color: var(--text);
  }
  ol {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--line);
    border-left: 4px solid var(--fault);
    border-radius: var(--radius-md);
    background: var(--surface-2);
  }
  li.warning {
    border-left-style: dashed;
  }
</style>
