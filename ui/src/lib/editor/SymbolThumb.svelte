<script lang="ts">
  import { instantiate } from '../symbols/instantiate';
  import { sourceOf } from '../symbols/library';
  import type { SymbolSpec } from '../symbols/manifest';

  let { spec }: { spec: SymbolSpec } = $props();

  const drawings = new Map<string, string>();

  function drawing(of: SymbolSpec): string {
    const known = drawings.get(of.id);
    if (known) return known;
    const made = instantiate(of, sourceOf(of), { id: `thumb-${of.id}`, x: 0, y: 0 }, new Set()).fragment.replace(/ transform="translate\(0 0\)"/, '');
    drawings.set(of.id, made);
    return made;
  }

  let margin = $derived(Math.max(spec.size.width, spec.size.height) * 0.04);
</script>

<svg class="thumb" viewBox="{-margin} {-margin} {spec.size.width + 2 * margin} {spec.size.height + 2 * margin}" aria-hidden="true" focusable="false">
  {@html drawing(spec)}
</svg>

<style>
  .thumb {
    display: block;
    width: 100%;
    height: 100%;
    color: var(--text);
    overflow: visible;
  }
</style>
