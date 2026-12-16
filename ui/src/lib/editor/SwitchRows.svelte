<script lang="ts">
  import { ANIMATIONS, MIXED, shared, shownWhile, switchAttribute, visibleChanges, WHENS, type Switch, type When } from './bindings';
  import type { Node } from './model';
  import NowMark from './NowMark.svelte';
  import type { Operations } from './operations.svelte';
  import RowRefusal from './RowRefusal.svelte';
  import type { Refusal } from './store.svelte';

  interface Props {
    ops: Operations;
    nodes: Node[];
    effect: Switch;
    live: boolean | null;
    editable: boolean;
    refusalOf: (field: string) => Refusal | undefined;
  }

  let { ops, nodes, effect, live, editable, refusalOf }: Props = $props();

  let act = $derived(ops.bindings.for(nodes.map((n) => n.path)));

  const CLASSES: { group: string; options: [string, string][] }[] = [
    { group: 'Normal: filled, hollow (no hue)', options: [['state-on', 'state-on'], ['state-off', 'state-off']] },
    { group: 'Abnormal: red, amber, green (hue)', options: [['fill-red-500', 'fill-red-500'], ['fill-amber-500', 'fill-amber-500'], ['fill-green-500', 'fill-green-500']] },
    { group: 'Kept for existing drawings', options: [['fill-gray-400', 'fill-gray-400']] },
  ];
  const KNOWN = new Set(CLASSES.flatMap((g) => g.options.map(([v]) => v)));

  function valueOf(when: When): { value: string; mixed: boolean } {
    const attribute = switchAttribute(effect, when);
    if (effect === 'visible') {
      const each = nodes.map((n) => (shownWhile(n, when) ? 'shown' : 'hidden'));
      return { value: each[0], mixed: each.some((v) => v !== each[0]) };
    }
    const s = shared(nodes, attribute);
    return { value: s.value ?? '', mixed: s.mixed };
  }

  function choose(when: When, value: string): void {
    const attribute = switchAttribute(effect, when);
    const field = attribute.replace('data-iron-', '');
    if (effect === 'visible') {
      void act.change(field, (n) => `setting of the visibility while ${when} of ${n} to ${value}`, (node) => visibleChanges(node, when, value === 'shown'));
      return;
    }
    void act.set(field, attribute, value === '' ? null : value, `${effect} while ${when}`);
  }
</script>

{#each WHENS as when (when)}
  {@const now = valueOf(when)}
  {@const field = switchAttribute(effect, when).replace('data-iron-', '')}
  <tr data-testid="row-{field}" data-now={live !== null && String(live) === when}>
    <th scope="row" class="when">{when}</th>
    <td class="effect">{effect === 'class' ? 'class' : effect === 'animate' ? 'animate' : 'visible'}</td>
    <td class="value">
      <select
        aria-label="{effect} while the tag is {when}"
        disabled={!editable}
        value={now.mixed ? MIXED : now.value}
        onchange={(e) => choose(when, e.currentTarget.value)}
        data-testid="select-{field}"
      >
        {#if now.mixed}<option value={MIXED} disabled>mixed</option>{/if}
        {#if effect === 'class'}
          <option value="">none</option>
          {#each CLASSES as g (g.group)}
            <optgroup label={g.group}>
              {#each g.options as [value, label] (value)}<option {value}>{label}</option>{/each}
            </optgroup>
          {/each}
          {#if now.value && !KNOWN.has(now.value)}<option value={now.value}>{now.value} · from the file</option>{/if}
        {:else if effect === 'animate'}
          <option value="">none</option>
          {#each ANIMATIONS as a (a)}<option value={a}>{a}</option>{/each}
        {:else}
          <option value="shown">shown</option>
          <option value="hidden">hidden</option>
        {/if}
      </select>
    </td>
    <td class="now"><NowMark on={live !== null && String(live) === when} /></td>
  </tr>
  {#if refusalOf(field)}<tr><td colspan="4"><RowRefusal refusal={refusalOf(field)} /></td></tr>{/if}
{/each}
