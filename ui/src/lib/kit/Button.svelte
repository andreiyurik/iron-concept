<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './icons';
  import type { Size, Variant } from './types';

  interface Props {
    variant?: Variant;
    size?: Size;
    icon?: IconName;
    type?: 'button' | 'submit';
    disabled?: boolean;
    pressed?: boolean;
    onclick?: (event: MouseEvent) => void;
    children: Snippet;
  }

  let { variant = 'secondary', size = 'md', icon, type = 'button', disabled = false, pressed, onclick, children }: Props = $props();
</script>

<button class="k-btn" data-variant={variant} data-size={size} {type} {disabled} aria-pressed={pressed} {onclick}>
  {#if icon}<Icon name={icon} size="sm" />{/if}
  {@render children()}
</button>
