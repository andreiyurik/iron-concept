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
    z-index: 10;
    max-height: 50vh;
    overflow-y: auto;
    margin: 0;
    padding: 0.75rem 1.25rem;
    background: #2a1416;
    border-bottom: 2px solid var(--alarm);
  }
  h2 {
    margin: 0 0 0.25rem;
    font-size: 1rem;
    color: var(--alarm);
  }
  .keeps,
  .message {
    margin: 0 0 0.5rem;
    color: var(--muted);
    font-size: 0.9rem;
  }
  .message {
    color: var(--text);
  }
  ol {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  li {
    padding: 0.4rem 0.6rem;
    background: var(--panel);
    border-left: 3px solid var(--alarm);
  }
  li.warning {
    border-left-color: var(--uncertain);
  }
  p {
    margin: 0;
  }
  .where {
    display: flex;
    flex-wrap: wrap;
    gap: 0.6rem;
    align-items: baseline;
  }
  .code {
    color: var(--alarm);
    font-weight: 700;
  }
  li.warning .code {
    color: var(--uncertain);
  }
  .path,
  .req {
    color: var(--muted);
  }
  .hint {
    color: var(--muted);
    font-size: 0.9rem;
  }
</style>
