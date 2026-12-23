<script lang="ts">
  import { untrack } from 'svelte';
  import { CommandFlow } from '../commandflow.svelte';
  import CommandConfirm from '../CommandConfirm.svelte';
  import type { Live } from '../live.svelte';
  import type { CommandDefinition } from '../types';
  import { buildActions } from './actions.svelte';
  import { listCommands } from './api';
  import Toast from '../kit/Toast.svelte';
  import CanvasToolbar from './CanvasToolbar.svelte';
  import ChangesPanel from './ChangesPanel.svelte';
  import EditorStart from './EditorStart.svelte';
  import ContextMenu from './ContextMenu.svelte';
  import Diagnostics from './Diagnostics.svelte';
  import type { Point } from './geometry';
  import { actionFor, type Region as RegionName } from './keys';
  import EditorBar from './EditorBar.svelte';
  import EditorStatus from './EditorStatus.svelte';
  import Inspector from './Inspector.svelte';
  import LeftPanel from './LeftPanel.svelte';
  import { Operations } from './operations.svelte';
  import Page from './Page.svelte';
  import Shortcuts from './Shortcuts.svelte';
  import SlotChoice from './SlotChoice.svelte';
  import { EditorStore } from './store.svelte';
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
  let commands = $state.raw<CommandDefinition[]>([]);
  let changes = $state(false);
  let help = $state(false);
  let diagnosticsOpen = $state(false);
  const ops = new Operations(store, view, { tags: () => live.tags, commands: () => commands });
  let menu = $state.raw<{ client: Point; page: Point | null; hidden: boolean; locked: boolean } | null>(null);
  let renaming = $state.raw<number[] | null>(null);
  const actions = buildActions(ops, {
    rename: () => {
      renaming = store.selected;
      left?.focusTree();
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
  let left = $state<{ objectsRegion(): Region; treeRegion(): Region; tagsRegion(): Region; focusTree(): void }>();
  let page = $state<Region>();
  let inspector = $state<Region>();
  let status = $state<Region>();
  let seen: string | null = null;
  let refusedSeen = 0;

  $effect(() => {
    const now = store.refusals.length;
    if (now > refusedSeen || store.phase === 'invalid') diagnosticsOpen = true;
    refusedSeen = now;
  });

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
    void live.dev?.generation;
    void listCommands().then((answer) => {
      if (typeof answer !== 'string') commands = answer;
    });
  });

  function chooseTag(tag: string): void {
    if (store.selection.length === 1) store.bindSelected(tag);
    else if (store.selection.length > 1) void ops.bindings.selected().bindTag(tag);
    else {
      const info = live.tags.find((t) => t.path === tag);
      if (info) void ops.create.fromTag(info, null);
    }
  }

  function chooseCommand(command: string): void {
    const known = commands.find((c) => c.command === command);
    if (!known) return;
    if (store.selected) void ops.bindings.bindCommandAt(store.selected, command);
    else void ops.create.button(known, null);
  }

  $effect(() => {
    if (store.mode === 'edit') flow.cancel();
  });

  function cycle(direction: number): void {
    const order = [bar, left?.objectsRegion(), left?.treeRegion(), left?.tagsRegion(), page, inspector, status].filter((r): r is Region => r !== undefined);
    const at = order.findIndex((r) => r.element().contains(document.activeElement));
    order[(at + direction + order.length) % order.length]?.focus();
  }

  function keys(e: KeyboardEvent): void {
    if (e.defaultPrevented || menu) return;
    const mod = e.ctrlKey || e.metaKey;
    const letter = e.key.toLowerCase();
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement;
    if ((e.key === 'Enter' || e.key === ' ') && (e.target instanceof HTMLButtonElement || e.target instanceof HTMLAnchorElement) && !e.ctrlKey && !e.metaKey) return;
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
    } else if (e.key === '?') {
      e.preventDefault();
      help = !help;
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

<div class="editor" data-chrome="engineering" data-testid="editor" data-mode={store.mode} data-phase={store.phase}>
  <EditorBar bind:this={bar} {store} simulated={live.dev !== null} bind:changes bind:help />
  {#if store.phase === 'missing'}
    <div class="missing" data-testid="editor-problem"><EditorStart tags={live.tags} missing={name} /></div>
  {:else}
    <CanvasToolbar {store} {ops} {view} {actions} />
    <div class="main">
      <LeftPanel bind:this={left} {store} {ops} {actions} tags={live.tags} states={live.states} {commands} bind:renaming onchoosetag={chooseTag} onchoosecommand={chooseCommand} />
      <div class="center">
        {#if store.phase === 'unavailable' || store.phase === 'failed'}
          <p class="banner" role="alert" data-testid="editor-problem">{store.problem}</p>
        {/if}
        <Page bind:this={page} {store} {ops} {view} states={live.states} tags={live.byPath} onask={flow.ask} refusal={(command, value) => (flow.blocks(command, value) ? 'This command is being sent.' : '')} onmenu={(client) => openMenu(client)} />
        <div class="notices">
          {#if store.banner}
            <div data-testid="stale-banner"><Toast kind="warning" onclose={() => (store.banner = '')}>{store.banner}</Toast></div>
          {/if}
          {#if store.notice}
            <div data-testid="editor-notice"><Toast kind="info" onclose={() => (store.notice = '')}>{store.notice}</Toast></div>
          {/if}
        </div>
        <CommandConfirm {flow} />
      </div>
      <Inspector bind:this={inspector} {store} {ops} {view} tags={live.tags} states={live.states} {commands} />
    </div>
    {#if changes}<ChangesPanel {store} onclose={() => (changes = false)} />{/if}
    {#if diagnosticsOpen}<Diagnostics {store} onclose={() => (diagnosticsOpen = false)} />{/if}
    <EditorStatus bind:this={status} {store} {view} bind:open={diagnosticsOpen} />
  {/if}
  <Shortcuts bind:open={help} />
  <SlotChoice {store} {ops} />
  <ContextMenu {actions} at={menu} onclose={() => (menu = null)} />
</div>

<style>
  .editor {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    background: var(--bg);
    color: var(--text);
  }
  .main {
    display: grid;
    flex: 1;
    grid-template-columns: 17.5rem minmax(0, 1fr) 20.5rem;
    min-height: 0;
  }
  .missing {
    flex: 1;
    overflow: auto;
  }
  .center {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--bg);
  }
  .center > :global(.canvas) {
    flex: 1;
  }
  .center > .banner {
    margin: var(--space-2) var(--space-4) 0;
  }
  .notices {
    position: absolute;
    right: var(--space-4);
    bottom: var(--space-3);
    left: var(--space-4);
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    max-width: 40rem;
    pointer-events: none;
  }
  .notices > :global(*) {
    pointer-events: auto;
  }
</style>
