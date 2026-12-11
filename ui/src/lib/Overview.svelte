<script lang="ts">
  import type { Area } from './areas';
  import type { AlarmView, TagState } from './types';
  import { countByPriority, humanize, outstanding, type PriorityCount } from './display';
  import { href } from './route.svelte';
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

<section class="panel" aria-labelledby="overview-heading" data-testid="overview">
  <h2 class="panel-title" id="overview-heading">Overview <span class="muted">{areas.length} {areas.length === 1 ? 'area' : 'areas'}</span></h2>
  <table>
    <thead>
      <tr><th scope="col">Area</th><th scope="col">Tags</th><th scope="col">Active alarms</th><th scope="col">Data quality</th></tr>
    </thead>
    <tbody>
      {#each rows as row (row.area.name)}
        <tr data-testid="overview-{row.area.name}">
          <td><a href={href('area', row.area.name)}>{humanize(row.area.name)}</a></td>
          <td class="num">{row.area.tags.length}</td>
          <td><div class="marks">
            {#each row.alarms as a (a.priority)}
              <span class="mark"><PriorityMark priority={a.priority} unacknowledged={a.unacknowledged} /> {a.total}</span>
            {:else}
              <span class="muted">none</span>
            {/each}
          </div></td>
          <td>
            {#if row.notGood === 0}
              <span class="muted">all GOOD</span>
            {:else}
              <span class="badge fault">{row.notGood} not GOOD</span>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
</section>

<style>
  .num {
    font-variant-numeric: tabular-nums;
  }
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
  a {
    color: var(--text);
    font-weight: 600;
  }
</style>
