<script lang="ts">
  import { untrack } from 'svelte';
  import { CommandFlow } from '../commandflow.svelte';
  import CommandConfirm from '../CommandConfirm.svelte';
  import type { Live } from '../live.svelte';
  import Diagnostics from './Diagnostics.svelte';
  import EditorBar from './EditorBar.svelte';
  import ElementTree from './ElementTree.svelte';
  import Inspector from './Inspector.svelte';
  import Page from './Page.svelte';
  import { EditorStore } from './store.svelte';
  import TagList from './TagList.svelte';

  let { name, live }: { name: string; live: Live } = $props();

  const store = new EditorStore(untrack(() => name));
  const flow = new CommandFlow();
  void store.open();

  let seen: string | null = null;
  let query = $state('');
  let elementCount = $derived(store.root ? countOf(store.root) : 0);

  function countOf(node: NonNullable<typeof store.root>): number {
    return node.children.reduce((n, child) => n + countOf(child), 1);
  }

  let devState = $derived.by(() => {
    const dev = live.dev;
    if (!dev) return '';
    return [dev.generation, dev.status, ...dev.diagnostics.map((d) => `${d.code} ${d.location.file}:${d.location.line}`)].join(' ');
  });

  $effect(() => {
    const now = devState;
    if (seen === null || now === seen) {
      seen = now;
      return;
    }
    seen = now;
    void store.recheck();
  });

  $effect(() => {
    store.connected = live.connection === 'live';
  });

  $effect(() => {
    if (store.mode === 'edit') flow.cancel();
  });

  function focusIn(region: Element): void {
    const target =
      region.querySelector<HTMLElement>('[data-focus]') ??
      region.querySelector<HTMLElement>('input:not(:disabled), [tabindex="0"], button:not(:disabled), a[href]');
    (target ?? (region as HTMLElement)).focus();
  }

  function cycle(direction: number): void {
    const regions = [...document.querySelectorAll('[data-region]')];
    if (regions.length === 0) return;
    const at = regions.findIndex((r) => r.contains(document.activeElement));
    focusIn(regions[(at + direction + regions.length) % regions.length]);
  }

  function keys(e: KeyboardEvent): void {
    const mod = e.ctrlKey || e.metaKey;
    const letter = e.key.toLowerCase();
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
    if (e.key === 'F6') {
      e.preventDefault();
      cycle(e.shiftKey ? -1 : 1);
    } else if (mod && e.key === 'Enter') {
      e.preventDefault();
      store.setMode(store.mode === 'edit' ? 'run' : 'edit');
    } else if (mod && letter === 's') {
      e.preventDefault();
      store.confirmSaved();
    } else if (typing) {
      return;
    } else if (mod && letter === 'z' && !e.shiftKey) {
      e.preventDefault();
      void store.undo();
    } else if (mod && (letter === 'y' || (letter === 'z' && e.shiftKey))) {
      e.preventDefault();
      void store.redo();
    } else if (e.key === 'Escape' && store.mode === 'edit') {
      store.deselect();
    }
  }
</script>

<svelte:window onkeydown={keys} />

<div class="editor" data-testid="editor" data-mode={store.mode} data-phase={store.phase}>
  <EditorBar {store} simulated={live.dev !== null} />
  {#if store.banner}
    <div class="banner notice" role="alert" data-testid="stale-banner">
      <p>{store.banner}</p>
      <button type="button" onclick={() => (store.banner = '')}>Dismiss</button>
    </div>
  {/if}
  {#if store.notice}
    <div class="banner notice neutral" role="status" data-testid="editor-notice">
      <p>{store.notice}</p>
      <button type="button" onclick={() => (store.notice = '')}>Dismiss</button>
    </div>
  {/if}
  <div class="main">
    <div class="left">
      <section class="elements" aria-labelledby="elements-heading" data-region="tree">
        <h2 class="label" id="elements-heading">Elements <span class="count">{elementCount}</span></h2>
        <ElementTree {store} />
      </section>
      <section class="tags" aria-labelledby="tags-heading" data-region="tags">
        <h2 class="label" id="tags-heading">Tags</h2>
        <TagList
          id="tags"
          tags={live.tags}
          states={live.states}
          label="Tags of the project"
          bind:query
          draggable={store.editable}
          onchoose={(tag) => store.bindSelected(tag)}
          ondrag={(tag) => {
            store.dragging = tag;
            if (!tag) store.dropTarget = null;
          }}
        />
        <p class="muted hint">Drag a tag onto an element, or press Enter to bind it to the selected one.</p>
      </section>
    </div>
    <div class="center">
      {#if store.phase === 'missing' || store.phase === 'unavailable' || store.phase === 'failed'}
        <p class="banner problem" role="alert" data-testid="editor-problem">
          {store.phase === 'missing' ? `No mimic named ${name}: ${store.file} does not exist.` : store.problem}
        </p>
      {/if}
      <Page {store} states={live.states} onask={flow.ask} />
      {#if store.mode === 'run'}<div class="commands"><CommandConfirm {flow} /></div>{/if}
    </div>
    <Inspector {store} tags={live.tags} states={live.states} />
  </div>
  <Diagnostics {store} />
</div>

<style>
  .editor {
    display: grid;
    flex: 1;
    grid-template-rows: auto auto auto minmax(0, 1fr) auto;
    min-height: 0;
  }
  .notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    margin: var(--space-2) var(--space-4) 0;
  }
  .notice.neutral {
    border-left-color: var(--text);
  }
  .main {
    display: grid;
    grid-template-columns: 19rem minmax(0, 1fr) 21rem;
    min-height: 0;
  }
  .left {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  .left section {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: var(--space-3) 0 var(--space-2);
  }
  .elements {
    flex: 1;
  }
  .left .tags {
    flex: 1;
    padding-inline: var(--space-3);
    border-top: 1px solid var(--line);
  }
  .label {
    display: flex;
    justify-content: space-between;
    margin-bottom: var(--space-2);
    padding: 0 var(--space-3);
    color: var(--muted);
    font-size: var(--text-xs);
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .tags .label {
    padding: 0;
  }
  .count {
    font-weight: 400;
  }
  .hint {
    padding-top: var(--space-2);
    font-size: var(--text-xs);
  }
  .center {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .center > :global(.canvas) {
    flex: 1;
  }
  .problem {
    margin: var(--space-3) var(--space-4) 0;
  }
  .commands {
    padding: 0 var(--space-4) var(--space-3);
    background: var(--bg);
  }
  @media (max-width: 1180px) {
    .main {
      grid-template-columns: 15rem minmax(0, 1fr) 17rem;
    }
  }
</style>
