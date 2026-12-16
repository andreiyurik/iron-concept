<script lang="ts">
  import DiagnosticText from '../DiagnosticText.svelte';
  import Button from '../kit/Button.svelte';
  import IconButton from '../kit/IconButton.svelte';
  import { key } from './model';
  import type { EditorStore } from './store.svelte';

  let { store, onclose }: { store: EditorStore; onclose: () => void } = $props();

  let region: HTMLElement;

  export function element(): HTMLElement {
    return region;
  }
</script>

<section class="strip" bind:this={region} aria-label="Diagnostics" data-testid="diagnostics">
  <header>
    <h2>Diagnostics</h2>
    <span class="muted">
      {#if store.phase === 'invalid'}The editor is read-only until {store.file} validates.{:else}Checked by the validator <code>iron validate</code> uses. A refused edit leaves the file unchanged.{/if}
    </span>
    <IconButton icon="close" size="sm" label="Close the diagnostics" onclick={onclose} />
  </header>
  {#if store.phase === 'invalid' || store.refusals.length > 0}
    <ol>
      {#each store.phase === 'invalid' ? store.invalid : [] as d, i (i)}
        <li class="item {d.severity}" data-testid="strip-{d.code}"><div class="text"><DiagnosticText {d} /></div></li>
      {/each}
      {#each store.refusals as refusal (key(refusal.target))}
        {#each refusal.diagnostics as d, i (i)}
          <li class="item {d.severity}" data-testid="strip-{d.code}">
            <div class="text"><DiagnosticText {d} /></div>
            <Button size="sm" onclick={() => store.select(refusal.target)}>Show element</Button>
          </li>
        {:else}
          <li class="item error" data-testid="strip-refused">
            <p class="text">The {refusal.label} was refused: {refusal.message}</p>
            <Button size="sm" onclick={() => store.select(refusal.target)}>Show element</Button>
          </li>
        {/each}
      {/each}
    </ol>
  {:else}
    <p class="none muted">No diagnostics: nothing was refused in this session.</p>
  {/if}
</section>

<style>
  .strip {
    max-height: 24vh;
    padding: 0 var(--space-4) var(--space-2);
    overflow-y: auto;
    border-top: 1px solid var(--line);
    background: var(--surface);
    font-size: var(--type-body);
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: var(--control-md);
  }
  h2 {
    font-size: var(--type-lead);
    font-weight: var(--weight-semibold);
  }
  header .muted {
    flex: 1;
    font-size: var(--type-body);
  }
  ol {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .item {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--line);
    border-left: 4px solid var(--fault);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
  }
  .item.warning {
    border-left-style: dashed;
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }
  .none {
    padding: var(--space-1) 0;
  }
</style>
