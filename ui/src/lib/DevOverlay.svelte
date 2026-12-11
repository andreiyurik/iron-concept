<script lang="ts">
  import type { DevStatus } from './types';

  let { dev }: { dev: DevStatus } = $props();

  let errors = $derived(dev.diagnostics.filter((d) => d.severity === 'error').length);
</script>

<aside class="overlay" role="alert" aria-labelledby="dev-overlay-heading" data-testid="dev-overlay">
  <h2 id="dev-overlay-heading">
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
        <p class="where">
          <span class="badge">{d.severity}</span>
          <code class="code">{d.code}</code>
          <code data-testid="diagnostic-location">{d.location.file}:{d.location.line}:{d.location.col}</code>
          {#if d.location.path}<span class="path">{d.location.path}</span>{/if}
        </p>
        <p class="what">{d.message}{#if d.requirement}<span class="req"> · {d.requirement}</span>{/if}</p>
        <p class="hint"><strong>hint:</strong> {d.hint}</p>
      </li>
    {/each}
  </ol>
</aside>

<style>
  .overlay {
    position: sticky;
    top: 0;
    z-index: 30;
    max-height: 50vh;
    overflow-y: auto;
    padding: var(--space-3) var(--space-5);
    border-bottom: 3px solid var(--fault);
    background: var(--surface);
    box-shadow: var(--shadow);
  }
  h2 {
    margin-bottom: var(--space-1);
    color: var(--fault);
    font-size: var(--text-md);
  }
  .keeps,
  .message {
    margin-bottom: var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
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
    border-left: 4px solid var(--fault);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  li.warning {
    border-left-style: dashed;
  }
  .where {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    align-items: baseline;
  }
  .code {
    color: var(--fault);
    font-weight: 700;
  }
  .path,
  .req,
  .hint {
    color: var(--muted);
  }
  .hint {
    font-size: var(--text-sm);
  }
</style>
