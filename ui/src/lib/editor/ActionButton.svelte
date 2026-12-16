<script lang="ts">
  import IconButton from '../kit/IconButton.svelte';
  import type { IconName } from '../kit/icons';
  import type { Action } from './actions.svelte';
  import type { EditorStore } from './store.svelte';
  import { press } from './toolbar';

  interface Props {
    action: Action | undefined;
    icon: IconName;
    store: EditorStore;
    pressed?: boolean;
  }

  let { action, icon, store, pressed }: Props = $props();
</script>

<IconButton {icon} label={action?.label ?? ''} shortcut={action?.key} {pressed} unavailable={action?.why() !== null} testid="action-{action?.id}" onclick={() => press(store, action)} />
