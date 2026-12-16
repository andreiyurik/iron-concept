<script lang="ts">
  import { untrack } from 'svelte';
  import { CommandFlow } from '../commandflow.svelte';
  import CommandConfirm from '../CommandConfirm.svelte';
  import type { Live } from '../live.svelte';
  import { buildActions } from './actions.svelte';
  import ContextMenu from './ContextMenu.svelte';
  import Diagnostics from './Diagnostics.svelte';
  import type { Point } from './geometry';
  import { actionFor, type Region as RegionName } from './keys';
  import EditorBar from './EditorBar.svelte';
  import ElementTree from './ElementTree.svelte';
  import Inspector from './Inspector.svelte';
  import { countOf } from './model';
  import { Operations } from './operations.svelte';
  import Page from './Page.svelte';
  import { EditorStore } from './store.svelte';
  import TagList from './TagList.svelte';
  import { ViewState } from './view.svelte';

  interface Region {
    element(): HTMLElement;
    focus(): void;
  }

  let { name, live }: { name: string; live: Live } = $props();

  const store = new EditorStore(
    untrack(() => name),
    { restartExpected: () => live.expectRestart() },
  );
  const flow = new CommandFlow();
  const view = new ViewState();
  const ops = new Operations(store, view);
  let menu = $state.raw<{ client: Point; page: Point | null; hidden: boolean; locked: boolean } | null>(null);
  let renaming = $state.raw<number[] | null>(null);
  const actions = buildActions(ops, {
    rename: () => {
      renaming = store.selected;
      treeList?.focus();
    },
    menu: () => openMenu(null),
    hide: () => store.selection.forEach((p) => store.toggleHidden(p)),
    lock: () => store.selection.forEach((p) => store.toggleLocked(p)),
  });
  void store.reload();

  function openMenu(client: Point | null): void {
    const first = store.selection[0];
    const anchor = document.querySelector('[data-testid="action-menu"]')?.getBoundingClientRect();
    menu = {
      client: client ?? { x: anchor?.left ?? 0, y: anchor?.bottom ?? 0 },
      page: client ? store.pointerAt : null,
      hidden: first ? store.hidden.has(first.join('/')) : false,
      locked: first ? store.locked.has(first.join('/')) : false,
    };
  }

  let bar = $state<Region>();
  let treeList = $state<{ focus(): void }>();
  let tagList = $state<{ focus(): void }>();
  let page = $state<Region>();
  let inspector = $state<Region>();
  let diagnostics = $state<Region>();
  let tagsSection = $state<HTMLElement>();
  let treeSection = $state<HTMLElement>();
  let seen: string | null = null;
  let query = $state('');

  let devState = $derived.by(() => {
    const dev = live.dev;
    if (!dev) return '';
    return [dev.generation, dev.status, ...dev.diagnostics.map((d) => `${d.code} ${d.location.file}:${d.location.line}`)].join(' ');
  });

  $effect(() => {
    const now = devState;
    if (seen !== null && now !== seen && live.dev) void store.observe(live.dev);
    seen = now;
  });

  $effect(() => store.setLink(live.connection));

  $effect(() => {
    if (store.mode === 'edit') flow.cancel();
  });

  function cycle(direction: number): void {
    const tree = treeSection && { element: () => treeSection as HTMLElement, focus: () => treeList?.focus() };
    const tags = tagsSection && { element: () => tagsSection as HTMLElement, focus: () => tagList?.focus() };
    const order = [bar, tree, tags, page, inspector, diagnostics].filter((r): r is Region => r !== undefined);
    const at = order.findIndex((r) => r.element().contains(document.activeElement));
    order[(at + direction + order.length) % order.length]?.focus();
  }

  function keys(e: KeyboardEvent): void {
    if (e.defaultPrevented || menu) return;
    const mod = e.ctrlKey || e.metaKey;
    const letter = e.key.toLowerCase();
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement;
    const region = ((document.activeElement as HTMLElement | null)?.closest<HTMLElement>('[data-region]')?.dataset.region ?? null) as RegionName;
    const id = store.mode === 'edit' || ['zoom-in', 'zoom-out', 'zoom-fit', 'zoom-actual'].includes(actionFor(e, { typing, region }) ?? '') ? actionFor(e, { typing, region }) : null;
    if (id && id !== 'undo' && id !== 'redo') {
      e.preventDefault();
      actions.get(id)?.run();
      return;
    }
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
      renaming = null;
    }
  }
</script>

<svelte:window onkeydown={keys} />

<div class="editor" data-testid="editor" data-mode={store.mode} data-phase={store.phase}>
  <EditorBar bind:this={bar} {store} {ops} {actions} simulated={live.dev !== null} />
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
      <section class="elements" aria-labelledby="elements-heading" data-region="tree" bind:this={treeSection}>
        <h2 class="subheading" id="elements-heading">Elements <span class="muted">{store.root ? countOf(store.root) : 0}</span></h2>
        <ElementTree bind:this={treeList} {store} {ops} {actions} bind:renaming />
      </section>
      <section class="tags" aria-labelledby="tags-heading" data-region="tags" bind:this={tagsSection}>
        <h2 class="subheading" id="tags-heading">Tags</h2>
        <TagList
          bind:this={tagList}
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
        <p class="muted">Drag a tag onto an element, or press Enter to bind it to the selected one.</p>
      </section>
    </div>
    <div class="center">
      {#if store.phase === 'missing' || store.phase === 'unavailable' || store.phase === 'failed'}
        <p class="banner" role="alert" data-testid="editor-problem">
          {store.phase === 'missing' ? `No mimic named ${name}: ${store.file} does not exist.` : store.problem}
        </p>
      {/if}
      <Page bind:this={page} {store} {ops} {view} {actions} states={live.states} onask={flow.ask} onmenu={(client) => openMenu(client)} />
      <CommandConfirm {flow} />
      <ContextMenu {actions} at={menu} onclose={() => (menu = null)} />
    </div>
    <Inspector bind:this={inspector} {store} {ops} {view} tags={live.tags} states={live.states} />
  </div>
  <Diagnostics bind:this={diagnostics} {store} />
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
  .neutral {
    border-left-color: var(--text);
  }
  .main {
    display: grid;
    grid-template-columns: 18.5rem minmax(0, 1fr) 19rem;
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
    flex: 1;
    flex-direction: column;
    min-height: 0;
    padding: 0 var(--space-3) var(--space-2);
  }
  .left .elements {
    padding-inline: 0;
  }
  .elements .subheading {
    padding-inline: var(--space-3);
  }
  .tags {
    border-top: 1px solid var(--line);
  }
  .left .subheading {
    display: flex;
    justify-content: space-between;
    margin: var(--space-3) 0 var(--space-2);
    font-size: var(--text-xs);
  }
  .left p {
    padding-top: var(--space-2);
    font-size: var(--text-xs);
  }
  .center {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    padding-bottom: var(--space-2);
    background: var(--bg);
  }
  .center > :global(.canvas) {
    flex: 1;
  }
  .center > :global(*:not(.canvas)) {
    margin: var(--space-2) var(--space-4) 0;
  }
  @media (max-width: 1180px) {
    .main {
      grid-template-columns: 15rem minmax(0, 1fr) 17rem;
    }
  }
</style>
