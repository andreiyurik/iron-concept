<script lang="ts">
  import type { Area } from './areas';
  import type { AlarmView, TagState } from './types';
  import { countByPriority, outstanding, type PriorityCount } from './display';
  import { href } from './route.svelte';
  import { titles } from './titles.svelte';
  import Badge from './kit/Badge.svelte';
  import Panel from './kit/Panel.svelte';
  import { link } from './link.svelte';
  import PriorityMark from './PriorityMark.svelte';

  let { areas, states, alarms }: { areas: Area[]; states: Record<string, TagState | null>; alarms: AlarmView[] } = $props();

  interface Row {
    area: Area;
    alarms: PriorityCount[];
    notGood: number;
  }

  let rows = $derived(
    areas.map((area): Row => {
      const paths = new Set(area.tags.map((t) => t.path));
      const active = outstanding(alarms).filter((a) => paths.has(a.tag));
      return {
        area,
        alarms: countByPriority(active),
        notGood: area.tags.filter((t) => (states[t.path]?.quality ?? 'UNKNOWN') !== 'GOOD').length,
      };
    }),
  );
</script>

<div data-testid="overview">
  <Panel title="Overview">
    {#snippet actions()}<span class="muted">{areas.length} {areas.length === 1 ? 'area' : 'areas'}</span>{/snippet}
    <table class="k-table">
      <thead>
        <tr><th scope="col">Area</th><th scope="col">Tags</th><th scope="col">Active alarms</th><th scope="col">Tags not GOOD</th></tr>
      </thead>
      <tbody>
        {#each rows as row (row.area.name)}
          <tr data-testid="overview-{row.area.name}">
            <td><a class="k-link" href={href('area', row.area.name)}>{titles.of(row.area.name)}</a></td>
            <td class="num">{row.area.tags.length}</td>
            <td><div class="marks">
              {#each row.alarms as a (a.priority)}
                <span class="mark"><PriorityMark priority={a.priority} unacknowledged={a.unacknowledged} /> {a.total}</span>
              {:else}
                <span class="muted">{link.blind ? 'not known' : 'none'}</span>
              {/each}
            </div></td>
            <td>
              {#if row.notGood === 0}
                <span class="muted">none</span>
              {:else}
                <Badge tone="fault">{row.notGood} not GOOD</Badge>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </Panel>
</div>

<style>
  .marks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
  }
  .mark {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
</style>
