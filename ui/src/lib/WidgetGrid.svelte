<script lang="ts">
  import AlarmTable from './AlarmTable.svelte';
  import CommandButton from './CommandButton.svelte';
  import type { CommandBoard } from './commandboard.svelte';
  import CommandPanel from './CommandPanel.svelte';
  import { areaOfTag, humanize, listedAlarms, outstanding, tagLabel } from './display';
  import Panel from './kit/Panel.svelte';
  import type { Live } from './live.svelte';
  import MimicDrawing from './MimicDrawing.svelte';
  import NoAlarms from './NoAlarms.svelte';
  import { href } from './route.svelte';
  import TagCard from './TagCard.svelte';
  import { RANGES } from './trend';
  import TrendView from './TrendView.svelte';
  import type { AlarmView, Widget, Words } from './types';
  import WidgetGrid from './WidgetGrid.svelte';

  const TREND_HEIGHT = 220;

  interface Props {
    widgets: Widget[];
    area: string;
    live: Live;
    alarms: AlarmView[];
    board: CommandBoard;
    selected: string | null;
    onselect: (path: string) => void;
  }

  let { widgets, area, live, alarms, board, selected, onselect }: Props = $props();

  let active = $derived(outstanding(alarms));

  function labelOf(path: string): string {
    return areaOfTag(path) === area ? tagLabel(path) : `${humanize(areaOfTag(path))} · ${tagLabel(path)}`;
  }

  let words = $derived(
    new Map(widgets.flatMap((w): [string, Words][] => (w.type === 'status' ? [[w.tag, { true: w.when_true, false: w.when_false }]] : []))),
  );

  function alarmsOf(areas: string[]): AlarmView[] {
    return listedAlarms(alarms).filter((a) => areas.length === 0 || areas.includes(areaOfTag(a.tag)));
  }

  function titleOf(shown: string): string {
    return live.dashboards.find((d) => d.name === shown)?.title ?? humanize(shown);
  }
</script>

{#snippet card(path: string, title: string | null, words?: Words)}
  {@const tag = live.byPath.get(path)}
  {#if tag}
    <TagCard
      {tag}
      state={live.states[path] ?? null}
      points={live.series[path] ?? []}
      now={live.now}
      alarms={active.filter((a) => a.tag === path)}
      selected={selected === path}
      label={title ?? labelOf(path)}
      {words}
      {onselect}
    />
  {:else}
    <p class="banner fault-text" data-testid="missing-tag">This page has no tag {path}. Reload the page.</p>
  {/if}
{/snippet}

<div class="host">
  <div class="grid">
    {#each widgets as widget, index (`${index}:${JSON.stringify(widget)}`)}
      <div class="cell" data-width={widget.type === 'heading' ? 'full' : widget.width} data-testid="widget-{widget.type}">
        {#if widget.type === 'numeric'}
          {@render card(widget.tag, widget.title)}
        {:else if widget.type === 'status'}
          {@render card(widget.tag, widget.title, { true: widget.when_true, false: widget.when_false })}
        {:else if widget.type === 'trend'}
          <Panel title={widget.title ?? 'Trend'}>
            {#snippet actions()}
              <span class="muted">{widget.span}</span>
              <a class="k-link" href={href('trends', widget.tags.join(','))}>Open in Trends ›</a>
            {/snippet}
            <TrendView
              paths={widget.tags}
              byPath={live.byPath}
              range={RANGES.find((r) => r.label === widget.span) ?? RANGES[1]}
              follow
              height={TREND_HEIGHT}
              {labelOf}
            />
          </Panel>
        {:else if widget.type === 'alarm_panel'}
          {@const shown = alarmsOf(widget.areas)}
          <Panel title={widget.title ?? (widget.areas.length > 0 ? `Alarms · ${widget.areas.map(titleOf).join(', ')}` : 'Alarms')}>
            {#snippet actions()}<a class="k-link" href={href('alarms')}>Alarm summary ›</a>{/snippet}
            {#if shown.length === 0}
              <p class="muted"><NoAlarms /></p>
            {:else}
              <AlarmTable
                alarms={shown}
                tags={live.byPath}
                states={live.states}
                now={live.now}
                onacknowledge={(a) => live.act(a, 'acknowledge')}
                {onselect}
              />
            {/if}
          </Panel>
        {:else if widget.type === 'mimic'}
          <Panel title={widget.title ?? humanize(widget.mimic)}>
            <MimicDrawing name={widget.mimic} generation={live.dev?.generation ?? 0} states={live.states} tags={live.byPath} {board} />
          </Panel>
        {:else if widget.type === 'faceplate'}
          <Panel title={widget.title ?? titleOf(widget.area)}>
            {#snippet actions()}<a class="k-link" href={href('area', widget.area)}>Open ›</a>{/snippet}
            <WidgetGrid widgets={widget.widgets} area={widget.area} {live} {alarms} {board} {selected} {onselect} />
          </Panel>
        {:else if widget.type === 'command_button'}
          <CommandButton
            command={widget.command}
            buttons={widget.buttons}
            title={widget.title ?? labelOf(widget.command)}
            {board}
            states={live.states}
            tags={live.byPath}
            {words}
          />
        {:else if widget.type === 'setpoint'}
          <CommandPanel
            title={widget.title ?? labelOf(widget.command)}
            states={live.states}
            scope={(def) => def.command === widget.command}
            tags={live.byPath}
            {board}
            {words}
            operator
          />
        {:else if widget.type === 'heading'}
          <h3 class="subheading">{widget.text}</h3>
        {:else}
          <p class="note">{widget.text}</p>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .host {
    container-type: inline-size;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(12, minmax(0, 1fr));
    gap: var(--space-3);
  }
  .cell {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-column: span 12;
    min-width: 0;
  }
  .cell > .subheading {
    margin: var(--space-2) 0 0;
  }
  .cell:first-child > .subheading {
    margin-top: 0;
  }
  .note {
    align-self: center;
    white-space: pre-line;
  }
  @container (min-width: 26rem) {
    .cell[data-width='quarter'],
    .cell[data-width='third'] {
      grid-column: span 6;
    }
  }
  @container (min-width: 56rem) {
    .cell[data-width='quarter'] {
      grid-column: span 3;
    }
    .cell[data-width='third'] {
      grid-column: span 4;
    }
    .cell[data-width='half'] {
      grid-column: span 6;
    }
    .cell[data-width='two_thirds'] {
      grid-column: span 8;
    }
  }
</style>
