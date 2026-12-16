<script lang="ts">
  import { ICONS, type IconName, type IconShape } from './icons';

  interface Props {
    name: IconName;
    size?: 'sm' | 'md' | 'lg';
    label?: string;
  }

  let { name, size = 'md', label }: Props = $props();

  let shape: IconShape = $derived(ICONS[name]);
</script>

<svg
  class="icon"
  data-size={size}
  viewBox={shape.viewBox}
  fill={shape.stroke ? 'none' : 'currentColor'}
  stroke={shape.stroke ? 'currentColor' : undefined}
  stroke-width={shape.stroke ? 1.25 : undefined}
  stroke-linejoin={shape.stroke ? 'round' : undefined}
  stroke-linecap={shape.stroke ? 'round' : undefined}
  role={label ? 'img' : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : 'true'}
  focusable="false"
>
  {@html shape.body}
</svg>

<style>
  .icon {
    flex: none;
    width: var(--icon-md);
    height: var(--icon-md);
  }
  .icon[data-size='sm'] {
    width: var(--icon-sm);
    height: var(--icon-sm);
  }
  .icon[data-size='lg'] {
    width: var(--icon-lg);
    height: var(--icon-lg);
  }
</style>
