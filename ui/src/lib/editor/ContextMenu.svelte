<script lang="ts">
  import { tick } from 'svelte';
  import type { Action } from './actions.svelte';
  import type { Point } from './geometry';
  import type { ActionId } from './keys';

  interface Props {
    actions: Map<ActionId, Action>;
    at: { client: Point; page: Point | null; hidden: boolean; locked: boolean } | null;
    onclose: () => void;
  }

  let { actions, at, onclose }: Props = $props();

  const SECTIONS: ActionId[][] = [
    ['cut', 'copy', 'paste', 'duplicate', 'delete'],
    ['front', 'forward', 'backward', 'back'],
    ['group', 'ungroup', 'enter-group', 'select-parent'],
    ['rename', 'hide', 'lock', 'select-all'],
  ];

  const EDGE = 4;

  let menu = $state<HTMLDivElement>();
  let opener: Element | null = null;
  let place = $state({ left: 0, top: 0 });

  function label(action: Action): string {
    if (action.id === 'paste' && at?.page) return 'Paste here';
    if (action.id === 'hide') return at?.hidden ? 'Show in the editor' : action.label;
    if (action.id === 'lock') return at?.locked ? 'Unlock in the editor' : action.label;
    return action.label;
  }

  $effect(() => {
    if (!at) return;
    opener = document.activeElement;
    void tick().then(() => {
      if (!menu) return;
      const r = menu.getBoundingClientRect();
      const below = innerHeight - at.client.y - EDGE;
      const top = r.height <= below ? at.client.y : at.client.y - r.height >= EDGE ? at.client.y - r.height : Math.max(EDGE, innerHeight - r.height - EDGE);
      place = { left: Math.max(EDGE, Math.min(at.client.x, innerWidth - r.width - EDGE)), top };
      menu.querySelector<HTMLElement>('[role="menuitem"]:not([aria-disabled="true"])')?.focus({ preventScroll: true });
      menu.querySelector<HTMLElement>(':focus')?.scrollIntoView({ block: 'nearest' });
    });
  });

  function close(): void {
    onclose();
    if (opener instanceof HTMLElement) opener.focus({ preventScroll: true });
  }

  function run(action: Action): void {
    if (action.why()) return;
    const page = at?.page ?? null;
    close();
    action.run(page);
  }

  function keys(e: KeyboardEvent): void {
    const items = [...(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const now = items.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: now + 1, ArrowUp: now - 1, Home: 0, End: items.length - 1 }[e.key];
    if (e.key === 'Escape' || e.key === 'Tab') {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (to !== undefined) {
      e.preventDefault();
      e.stopPropagation();
      const item = items[(to + items.length) % items.length];
      item?.focus({ preventScroll: true });
      item?.scrollIntoView({ block: 'nearest' });
    }
  }
</script>

{#if at}
  <div class="scrim" role="presentation" onpointerdown={close} oncontextmenu={(e) => (e.preventDefault(), close())}></div>
  <div class="menu" role="menu" tabindex="-1" aria-label="Actions" bind:this={menu} style="left: {place.left}px; top: {place.top}px" onkeydown={keys} data-testid="context-menu">
    {#each SECTIONS as section, i (i)}
      {#if i > 0}<div class="separator" role="separator"></div>{/if}
      {#each section.flatMap((id) => actions.get(id) ?? []) as action (action.id)}
        {@const why = action.why()}
        <button type="button" role="menuitem" aria-disabled={why !== null} title={why ?? undefined} onclick={() => run(action)} data-testid="menu-{action.id}">
          <span>{label(action)}</span><kbd>{action.key ?? ''}</kbd>
        </button>
      {/each}
    {/each}
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
  }
  .menu {
    position: fixed;
    z-index: 21;
    display: flex;
    flex-direction: column;
    min-width: 15rem;
    max-width: calc(100vw - 8px);
    max-height: calc(100vh - 8px);
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: var(--space-1) 0;
    border: 1px solid var(--muted);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: 0 0 0 1px var(--surface);
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-5);
    min-height: 1.75rem;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: 0;
    background: transparent;
    font-weight: 400;
    text-align: left;
  }
  button:hover:not([aria-disabled='true']),
  button:focus-visible {
    background: var(--surface-2);
    outline: none;
    box-shadow: inset 2px 0 0 var(--text);
  }
  button[aria-disabled='true'] {
    color: var(--muted);
    opacity: 0.55;
    cursor: default;
  }
  kbd {
    color: var(--muted);
    font-family: var(--font-sans);
    font-size: var(--text-xs);
  }
  .separator {
    height: 1px;
    margin: var(--space-1) 0;
    background: var(--line);
  }
  @media (pointer: coarse) {
    button {
      min-height: 2.75rem;
    }
  }
</style>
