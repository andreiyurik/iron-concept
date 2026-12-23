<script lang="ts">
  import type { Area } from './areas';
  import type { AlarmView, Point, TagState } from './types';
  import { humanize, outstanding } from './display';
  import { titles } from './titles.svelte';
  import { href } from './route.svelte';
  import Panel from './kit/Panel.svelte';
  import TagCard from './TagCard.svelte';

  interface Props {
    area: Area;
    states: Record<string, TagState | null>;
    series: Record<string, Point[]>;
    alarms: AlarmView[];
    now: number;
    selected: string | null;
    screen?: string;
    onselect: (path: string) => void;
  }

  let { area, states, series, alarms, now, selected, screen, onselect }: Props = $props();

  let active = $derived(outstanding(alarms));
</script>

<div data-testid="area-{area.name}">
  <Panel title={titles.of(area.name)}>
    {#snippet actions()}<span class="muted">{area.tags.length} {area.tags.length === 1 ? 'tag' : 'tags'}</span>{#if screen}<a class="k-link" href={href('area', area.name)} data-testid="area-dashboard">{screen} ›</a>{/if}{/snippet}
    {#each area.groups as group (group.name)}
      {#if group.name}<h3 class="subheading">{group.name.split('.').map(humanize).join(' · ')}</h3>{/if}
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
  </Panel>
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 14rem), 1fr));
    gap: var(--space-3);
  }
  .grid + .subheading,
  .subheading:not(:first-child) {
    margin-top: var(--space-4);
  }
  .subheading:first-child {
    margin-top: 0;
  }
</style>
