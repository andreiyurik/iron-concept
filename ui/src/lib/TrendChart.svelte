<script lang="ts" module>
  import type { Quality, TagInfo, TagState } from './types';

  export interface Pen {
    path: string;
    label: string;
    detail: string | null;
    unit: string | null;
    tag: TagInfo | undefined;
  }

  const STYLES = [
    { dash: [] as number[], tone: '--text' },
    { dash: [8, 4], tone: '--text' },
    { dash: [2, 3], tone: '--text' },
    { dash: [] as number[], tone: '--muted' },
    { dash: [8, 4], tone: '--muted' },
    { dash: [2, 3], tone: '--muted' },
  ];

  export function penStyle(index: number): { dash: number[]; tone: string } {
    return STYLES[index % STYLES.length];
  }
</script>

<script lang="ts">
  import uPlot from 'uplot';
  import 'uplot/dist/uPlot.min.css';
  import { untrack } from 'svelte';
  import { axisTime, formatReading } from './display';
  import { link } from './link.svelte';
  import QualityBadge from './QualityBadge.svelte';
  import type { Columns } from './trend';

  const NO_UNIT = 'value';

  let { pens, data, qualities, from, to, height = 340 }: { pens: Pen[]; data: Columns; qualities: (Quality | null)[][]; from: number; to: number; height?: number } = $props();

  let host: HTMLDivElement;
  let chart: uPlot | undefined;
  let bounds = { from: 0, to: 0 };
  let cursor = $state<number | null>(null);
  let theme = $state(0);

  let last = $derived(data[0] ? data[0].length - 1 : 0);
  let at = $derived(cursor ?? last);

  function scaleOf(pen: Pen): string {
    return pen.unit ?? NO_UNIT;
  }

  function clockLabels(_: uPlot, splits: number[]): string[] {
    return splits.map((s, i) => axisTime(s * 1000, i === 0 ? null : splits[i - 1] * 1000));
  }

  function css(name: string): string {
    return getComputedStyle(host).getPropertyValue(name).trim();
  }

  function axis(scale: string, index: number, line: string, muted: string): uPlot.Axis {
    return {
      scale,
      side: index % 2 === 0 ? 3 : 1,
      label: scale === NO_UNIT ? undefined : scale,
      stroke: muted,
      size: 64,
      grid: { show: index === 0, stroke: line, width: 1 },
      ticks: { stroke: line, width: 1 },
    };
  }

  function build(): uPlot {
    const line = css('--line');
    const muted = css('--muted');
    const scales = [...new Set(pens.map(scaleOf))];
    const options: uPlot.Options = {
      width: host.clientWidth,
      height,
      legend: { show: false },
      cursor: { drag: { x: false, y: false } },
      scales: { x: { time: true, range: () => [bounds.from / 1000, bounds.to / 1000] } },
      axes: [
        { stroke: muted, values: clockLabels, grid: { stroke: line, width: 1 }, ticks: { stroke: line, width: 1 } },
        ...scales.map((scale, index) => axis(scale, index, line, muted)),
      ],
      series: [
        {},
        ...pens.map((pen, index) => ({
          label: pen.label,
          scale: scaleOf(pen),
          stroke: css(penStyle(index).tone),
          dash: penStyle(index).dash,
          width: 1.5,
          spanGaps: false,
          points: { show: false },
          paths: uPlot.paths.stepped!({ align: 1 }),
        })),
      ],
      hooks: { setCursor: [(u) => (cursor = u.cursor.idx ?? null)] },
    };
    return new uPlot(options, untrack(() => data) as uPlot.AlignedData, host);
  }

  $effect(() => {
    const dark = matchMedia('(prefers-color-scheme: dark)');
    const changed = () => theme++;
    dark.addEventListener('change', changed);
    return () => dark.removeEventListener('change', changed);
  });

  $effect(() => {
    void theme;
    void pens;
    chart = build();
    const resize = new ResizeObserver(() => chart?.setSize({ width: host.clientWidth, height }));
    resize.observe(host);
    return () => {
      resize.disconnect();
      chart?.destroy();
      chart = undefined;
    };
  });

  $effect(() => {
    bounds = { from, to };
    chart?.setData(data as uPlot.AlignedData, true);
  });

  function dash(index: number): string {
    return penStyle(index).dash.join(' ');
  }

  function reading(index: number): string {
    const value = data[index + 1]?.[at];
    return value === null || value === undefined ? '—' : formatReading(value, pens[index].tag);
  }

  function stateOf(index: number): TagState | null {
    const quality = qualities[index]?.[at] ?? null;
    if (quality === null) return null;
    const lost = link.blind && cursor === null && quality === 'GOOD';
    const ts = (data[0][at] ?? 0) * 1000;
    return { value: data[index + 1]?.[at] ?? null, quality: lost ? 'UNCERTAIN' : quality, ts, clock_suspect: false, last_known: lost };
  }
</script>

<div class="trend" data-testid="trend-chart" data-series={pens.length} data-points={data[0]?.length ?? 0}>
  <div class="plot" style:height="{height}px" bind:this={host}></div>
  <table class="legend k-table" data-testid="trend-legend">
    <thead>
      <tr><th scope="col">Pen</th><th scope="col">Tag</th><th scope="col" class="num">{cursor === null ? 'Latest' : 'At cursor'}</th><th scope="col"><span class="visually-hidden">Unit</span></th></tr>
    </thead>
    <tbody>
      {#each pens as pen, index (pen.path)}
        <tr data-testid="pen-{pen.path}">
          <td>
            <svg width="40" height="10" aria-hidden="true">
              <line x1="0" y1="5" x2="40" y2="5" stroke="var({penStyle(index).tone})" stroke-width="2" stroke-dasharray={dash(index)} />
            </svg>
          </td>
          <td><span title={pen.path}>{pen.label}</span>{#if pen.detail}{' '}<span class="quiet">{pen.detail}</span>{/if}</td>
          <td class="num"><QualityBadge state={stateOf(index)} tag={pen.tag} testid="pen-quality-{pen.path}" /> <span data-testid="pen-value-{pen.path}">{reading(index)}</span></td>
          <td class="unit quiet">{pen.unit ?? ''}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .plot {
    width: 100%;
  }
  .plot :global(.u-over) {
    cursor: crosshair;
  }
  .legend {
    margin-top: var(--space-2);
  }
  .quiet {
    color: var(--muted);
  }
  .unit {
    width: 1%;
    padding-left: 0;
    white-space: nowrap;
  }
  .num {
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  td:first-child {
    width: 3rem;
  }
</style>
