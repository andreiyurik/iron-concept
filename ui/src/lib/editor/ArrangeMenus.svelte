<script lang="ts">
  import Menu from '../kit/Menu.svelte';
  import type { IconName } from '../kit/icons';
  import type { MenuEntry } from '../kit/types';
  import type { Action } from './actions.svelte';
  import ActionButton from './ActionButton.svelte';
  import type { ActionId } from './keys';
  import type { Operations } from './operations.svelte';
  import type { EditorStore } from './store.svelte';
  import { press } from './toolbar';

  interface Props {
    store: EditorStore;
    ops: Operations;
    actions: Map<ActionId, Action>;
  }

  let { store, ops, actions }: Props = $props();

  const ALIGN: ActionId[] = ['align-left', 'align-centre', 'align-right', 'align-top', 'align-middle', 'align-bottom', 'distribute-x', 'distribute-y'];
  const ORDER: ActionId[] = ['front', 'forward', 'backward', 'back'];

  function entries(ids: ActionId[]): MenuEntry[] {
    return ids.flatMap((id) => {
      const action = actions.get(id);
      return action ? [{ id, label: action.label, shortcut: action.key, icon: id as IconName, unavailable: action.why() !== null }] : [];
    });
  }

  function run(id: string): void {
    press(store, actions.get(id as ActionId));
  }
</script>

<div class="group" role="group" aria-label="Group">
  <ActionButton action={actions.get('group')} icon="group" {store} />
  <ActionButton action={actions.get('ungroup')} icon="ungroup" {store} />
</div>
<Menu label="Align" icon="align-left" size="md" variant="ghost" items={entries(ALIGN)} testid="align-menu" onselect={run} />
<span class="reference" data-testid="align-reference">{ops.reference()}</span>
<Menu label="Order" icon="front" size="md" variant="ghost" items={entries(ORDER)} testid="order-menu" onselect={run} />

<style>
  .group {
    display: flex;
    gap: var(--space-0);
  }
  .reference {
    min-width: 5rem;
    color: var(--muted);
    font-size: var(--type-body);
    white-space: nowrap;
  }
</style>
