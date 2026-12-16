<script lang="ts">
  import type { Action } from './actions.svelte';
  import type { IconName } from './Icon.svelte';
  import type { ActionId } from './keys';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import ToolButton from './ToolButton.svelte';

  interface Props {
    store: EditorStore;
    ops: Operations;
    actions: Map<ActionId, Action>;
  }

  let { store, ops, actions }: Props = $props();

  const GROUPS: { label: string; tools: [ActionId, IconName][] }[] = [
    {
      label: 'Align',
      tools: [
        ['align-left', 'align-left'],
        ['align-centre', 'align-centre'],
        ['align-right', 'align-right'],
        ['align-top', 'align-top'],
        ['align-middle', 'align-middle'],
        ['align-bottom', 'align-bottom'],
        ['distribute-x', 'distribute-x'],
        ['distribute-y', 'distribute-y'],
      ],
    },
    {
      label: 'Order',
      tools: [
        ['front', 'front'],
        ['forward', 'forward'],
        ['backward', 'backward'],
        ['back', 'back'],
      ],
    },
    {
      label: 'Group',
      tools: [
        ['group', 'group'],
        ['ungroup', 'ungroup'],
      ],
    },
  ];
</script>

{#each GROUPS as group (group.label)}
  <span class="divider" aria-hidden="true"></span>
  <div class="group" role="group" aria-label={group.label}>
    {#if group.label === 'Align'}<span class="label" aria-hidden="true">{group.label}</span>{/if}
    {#each group.tools as [id, icon] (id)}<ToolButton action={actions.get(id)} {icon} {store} />{/each}
    {#if group.label === 'Align'}<span class="reference" data-testid="align-reference">{ops.reference()}</span>{/if}
  </div>
{/each}

<style>
  .group {
    display: flex;
    align-items: center;
    gap: 1px;
  }
  .label {
    margin-right: var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .reference {
    min-width: 5.25rem;
    margin-left: var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  .divider {
    width: 1px;
    height: 1.5rem;
    margin: 0 var(--space-1);
    background: var(--line);
  }
  @media (max-width: 1320px) {
    .label {
      display: none;
    }
    .reference {
      min-width: 0;
    }
    .divider {
      margin: 0;
    }
  }
</style>
