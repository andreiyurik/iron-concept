<script lang="ts">
  import Icon from './Icon.svelte';
  import type { IconName } from './icons';
  import Tooltip from './Tooltip.svelte';
  import type { Size, Variant } from './types';

  interface Props {
    icon: IconName;
    label: string;
    shortcut?: string;
    variant?: Variant;
    size?: Size;
    disabled?: boolean;
    pressed?: boolean;
    onclick?: (event: MouseEvent) => void;
  }

  let { icon, label, shortcut, variant = 'ghost', size = 'md', disabled = false, pressed, onclick }: Props = $props();

  const tipId = $props.id();
</script>

<Tooltip {label} {shortcut} id={tipId}>
  <button class="k-btn" type="button" data-variant={variant} data-size={size} aria-label={label} aria-describedby={tipId} aria-pressed={pressed} {disabled} {onclick}>
    <Icon name={icon} size={size === 'lg' ? 'lg' : 'md'} />
  </button>
</Tooltip>
