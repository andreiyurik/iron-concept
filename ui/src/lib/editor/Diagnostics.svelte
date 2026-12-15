<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import { key } from './model';
  import type { EditorStore } from './store.svelte';

  let { store }: { store: EditorStore } = $props();

  let summary = $derived.by(() => {
    if (store.phase === 'invalid') return `${store.invalid.length} in ${store.file}: the editor is read-only until it validates`;
    const n = store.refusals.length;
    if (n === 0) return 'none';
    return `${n} refused ${n === 1 ? 'edit' : 'edits'} · the file is unchanged by ${n === 1 ? 'it' : 'them'}`;
  });

  let region: HTMLElement;

  export function element(): HTMLElement {
    return region;
  }

  export function focus(): void {
    (region.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled)') ?? region).focus();
  }
</script>

<section class="strip" bind:this={region} aria-label="Diagnostics" data-region="diagnostics" tabindex="-1" data-testid="diagnostics">
  <header>
    <h2 class="subheading">Diagnostics</h2>
    <span class="muted" data-testid="diagnostics-summary">{summary}</span>
    <span class="muted right">checked by the validator iron validate uses</span>
  </header>
  {#if store.phase === 'invalid' || store.refusals.length > 0}
    <ol>
      {#each store.phase === 'invalid' ? store.invalid : [] as d, i (i)}
        <li class="banner {d.severity}" data-testid="strip-{d.code}"><div class="text"><DiagnosticText {d} /></div></li>
      {/each}
      {#each store.refusals as refusal (key(refusal.target))}
        {#each refusal.diagnostics as d, i (i)}
          <li class="banner {d.severity}" data-testid="strip-{d.code}">
            <div class="text"><DiagnosticText {d} /></div>
            <button type="button" onclick={() => store.select(refusal.target)}>Show element</button>
          </li>
        {:else}
          <li class="banner error" data-testid="strip-refused">
            <p class="text">The {refusal.label} was refused: {refusal.message}</p>
            <button type="button" onclick={() => store.select(refusal.target)}>Show element</button>
          </li>
        {/each}
      {/each}
    </ol>
  {/if}
</section>

<style>
  .strip {
    max-height: 30vh;
    padding: var(--space-2) var(--space-4) var(--space-3);
    overflow-y: auto;
    border-top: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--text-sm);
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-2) var(--space-4);
    min-height: 1.5rem;
  }
  .subheading {
    margin: 0;
    font-size: var(--text-xs);
  }
  .right {
    margin-left: auto;
  }
  ol {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: var(--space-2) 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
  }
  li.warning {
    border-left-style: dashed;
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }
</style>
