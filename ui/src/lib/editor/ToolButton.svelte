<script lang="ts">
  import type { Action } from './actions.svelte';
  import Icon, { type IconName } from './Icon.svelte';
  import type { EditorStore } from './store.svelte';

  interface Props {
    action: Action | undefined;
    icon: IconName;
    store: EditorStore;
    pressed?: boolean;
  }

  let { action, icon, store, pressed }: Props = $props();

  let why = $derived(action?.why() ?? null);

  function press(): void {
    if (!action) return;
    if (why) store.notice = `${action.label}: ${why}`;
    else action.run(null);
  }
</script>

<button
  type="button"
  class="tool"
  aria-label={action?.label}
  aria-disabled={why !== null}
  aria-pressed={pressed}
  title={why ? `${action?.title} — ${why}` : action?.title}
  onclick={press}
  data-testid="action-{action?.id}"><Icon name={icon} /></button
>

<style>
  .tool {
    display: grid;
    place-items: center;
    width: 1.75rem;
    min-width: 1.75rem;
    height: 1.75rem;
    padding: 0;
    border-color: transparent;
    background: transparent;
    color: var(--text);
  }
  .tool:hover {
    border-color: var(--line);
    background: var(--surface-2);
  }
  .tool[aria-disabled='true'] {
    color: var(--muted);
    opacity: 0.5;
    cursor: default;
  }
  .tool[aria-pressed='true'] {
    border-color: var(--muted);
    background: var(--surface-2);
  }
  @media (pointer: coarse) {
    .tool {
      width: 2.75rem;
      min-width: 2.75rem;
      height: 2.75rem;
    }
  }
</style>
