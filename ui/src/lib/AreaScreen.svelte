<script lang="ts">
  import type { Area } from './areas';
  import type { AlarmView, Point, TagState } from './types';
  import { humanize, outstanding } from './display';
  import TagCard from './TagCard.svelte';

  interface Props {
    area: Area;
    states: Record<string, TagState | null>;
    series: Record<string, Point[]>;
    alarms: AlarmView[];
    now: number;
    selected: string | null;
    onselect: (path: string) => void;
  }

  let { area, states, series, alarms, now, selected, onselect }: Props = $props();

  let active = $derived(outstanding(alarms));
</script>

<section class="panel area" aria-labelledby="area-{area.name}" data-testid="area-{area.name}">
  <h2 class="panel-title" id="area-{area.name}">
    {humanize(area.name)}
    <span class="muted">{area.tags.length} {area.tags.length === 1 ? 'tag' : 'tags'}</span>
  </h2>
  {#each area.groups as group (group.name)}
    {#if group.name}<h3 class="subheading">{group.name}</h3>{/if}
    <div class="grid">
      {#each group.tags as tag (tag.path)}
        <TagCard
          {tag}
          state={states[tag.path] ?? null}
          points={series[tag.path] ?? []}
          {now}
          alarms={active.filter((a) => a.tag === tag.path)}
          selected={selected === tag.path}
          {onselect}
        />
      {/each}
    </div>
  {/each}
</section>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 200px), 1fr));
    gap: var(--space-2);
  }
</style>
