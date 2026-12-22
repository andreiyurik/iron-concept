<script lang="ts">
  import { untrack } from 'svelte';
  import { CommandBoard } from './commandboard.svelte';
  import { humanize } from './display';
  import type { Live } from './live.svelte';
  import { href } from './route.svelte';
  import type { AlarmView, Dashboard, Widget } from './types';
  import WidgetGrid from './WidgetGrid.svelte';

  interface Props {
    dashboard: Dashboard;
    live: Live;
    alarms: AlarmView[];
    tagCount: number;
    selected: string | null;
    onselect: (path: string) => void;
  }

  let { dashboard, live, alarms, tagCount, selected, onselect }: Props = $props();

  function hasControls(widgets: Widget[]): boolean {
    return widgets.some((w) => w.type === 'command_button' || w.type === 'setpoint' || (w.type === 'faceplate' && hasControls(w.widgets)));
  }

  const board = new CommandBoard();
  let controls = $derived(hasControls(dashboard.widgets));

  $effect(() => {
    if (controls) return untrack(() => board.start());
  });
</script>

<section class="dashboard" data-testid="dashboard-{dashboard.name}">
  <header>
    <h2>{dashboard.title ?? humanize(dashboard.name)}</h2>
    {#if tagCount > 0}
      <a class="k-link" href={href('area', `${dashboard.name}/all`)} data-testid="all-tags">All {tagCount} {tagCount === 1 ? 'tag' : 'tags'} ›</a>
    {/if}
  </header>
  <WidgetGrid widgets={dashboard.widgets} area={dashboard.name} {live} {alarms} {board} {selected} {onselect} />
</section>

<style>
  .dashboard {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-3);
  }
  h2 {
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }
</style>
