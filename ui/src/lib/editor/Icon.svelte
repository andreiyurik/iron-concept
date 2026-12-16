<script lang="ts" module>
  export type IconName =
    | 'align-left'
    | 'align-centre'
    | 'align-right'
    | 'align-top'
    | 'align-middle'
    | 'align-bottom'
    | 'distribute-x'
    | 'distribute-y'
    | 'forward'
    | 'backward'
    | 'front'
    | 'back'
    | 'group'
    | 'ungroup'
    | 'duplicate'
    | 'delete'
    | 'grid'
    | 'zoom-in'
    | 'zoom-out'
    | 'zoom-fit'
    | 'more'
    | 'eye'
    | 'eye-off'
    | 'lock'
    | 'unlock';

  type Paint = 'none' | 'surface' | 'ink';

  const SHAPES: Record<IconName, [string, Paint][]> = {
    'align-left': [['M2.5 1.5V14.5M4.5 3.5H12.5V6.5H4.5ZM4.5 9.5H9.5V12.5H4.5Z', 'none']],
    'align-centre': [['M8 1V15M3.5 3.5H12.5V6.5H3.5ZM5.5 9.5H10.5V12.5H5.5Z', 'none']],
    'align-right': [['M13.5 1.5V14.5M3.5 3.5H11.5V6.5H3.5ZM6.5 9.5H11.5V12.5H6.5Z', 'none']],
    'align-top': [['M1.5 2.5H14.5M3.5 4.5H6.5V12.5H3.5ZM9.5 4.5H12.5V9.5H9.5Z', 'none']],
    'align-middle': [['M1 8H15M3.5 3.5H6.5V12.5H3.5ZM9.5 5.5H12.5V10.5H9.5Z', 'none']],
    'align-bottom': [['M1.5 13.5H14.5M3.5 3.5H6.5V11.5H3.5ZM9.5 6.5H12.5V11.5H9.5Z', 'none']],
    'distribute-x': [['M1.5 2.5V13.5M14.5 2.5V13.5M5.5 4.5H10.5V11.5H5.5Z', 'none']],
    'distribute-y': [['M2.5 1.5H13.5M2.5 14.5H13.5M4.5 5.5H11.5V10.5H4.5Z', 'none']],
    forward: [['M1.5 1.5H10.5V10.5H1.5Z', 'surface'], ['M5.5 5.5H14.5V14.5H5.5Z', 'ink']],
    backward: [['M5.5 5.5H14.5V14.5H5.5Z', 'ink'], ['M1.5 1.5H10.5V10.5H1.5Z', 'surface']],
    front: [['M1.5 1.5H8.5V8.5H1.5Z', 'surface'], ['M4.5 4.5H11.5V11.5H4.5Z', 'surface'], ['M7.5 7.5H14.5V14.5H7.5Z', 'ink']],
    back: [['M7.5 7.5H14.5V14.5H7.5Z', 'ink'], ['M4.5 4.5H11.5V11.5H4.5Z', 'surface'], ['M1.5 1.5H8.5V8.5H1.5Z', 'surface']],
    group: [['M1.5 1.5H3.5M5.5 1.5H7.5M9.5 1.5H11.5M13.5 1.5V3.5M13.5 5.5V7.5M13.5 9.5V11.5M14.5 14.5H12.5M10.5 14.5H8.5M6.5 14.5H4.5M1.5 12.5V10.5M1.5 8.5V6.5M1.5 4.5V2.5M4.5 4.5H8.5V8.5H4.5ZM7.5 7.5H11.5V11.5H7.5Z', 'none']],
    ungroup: [['M1.5 1.5H7.5V7.5H1.5ZM8.5 8.5H14.5V14.5H8.5Z', 'none']],
    duplicate: [['M1.5 4.5H11.5V14.5H1.5ZM4.5 4.5V1.5H14.5V11.5H11.5', 'none']],
    delete: [['M1.5 3.5H14.5M5.5 3.5V1.5H10.5V3.5M3.5 3.5L4.5 14.5H11.5L12.5 3.5M6.5 6V12M9.5 6V12', 'none']],
    grid: [['M1.5 1.5H14.5V14.5H1.5ZM5.5 1.5V14.5M10.5 1.5V14.5M1.5 5.5H14.5M1.5 10.5H14.5', 'none']],
    'zoom-in': [['M6.5 1.5A5 5 0 1 0 6.51 1.5ZM10 10L14.5 14.5M4 6.5H9M6.5 4V9', 'none']],
    'zoom-out': [['M6.5 1.5A5 5 0 1 0 6.51 1.5ZM10 10L14.5 14.5M4 6.5H9', 'none']],
    'zoom-fit': [['M1.5 5.5V1.5H5.5M10.5 1.5H14.5V5.5M14.5 10.5V14.5H10.5M5.5 14.5H1.5V10.5M5.5 5.5H10.5V10.5H5.5Z', 'none']],
    more: [['M3 8H3.01M8 8H8.01M13 8H13.01', 'none']],
    eye: [['M1 8C3 4.5 5.5 3 8 3S13 4.5 15 8C13 11.5 10.5 13 8 13S3 11.5 1 8ZM8 5.5A2.5 2.5 0 1 0 8.01 5.5Z', 'none']],
    'eye-off': [['M1 8C3 4.5 5.5 3 8 3S13 4.5 15 8C13 11.5 10.5 13 8 13S3 11.5 1 8ZM2 14L14 2', 'none']],
    lock: [['M3.5 7.5H12.5V14.5H3.5ZM5.5 7.5V5A2.5 2.5 0 0 1 10.5 5V7.5M8 10V12', 'none']],
    unlock: [['M3.5 7.5H12.5V14.5H3.5ZM5.5 7.5V5A2.5 2.5 0 0 1 10.5 5M8 10V12', 'none']],
  };

  const ROUND = new Set<IconName>(['zoom-in', 'zoom-out', 'more', 'eye', 'eye-off', 'lock', 'unlock']);
</script>

<script lang="ts">
  let { name }: { name: IconName } = $props();
</script>

<svg class="icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" focusable="false">
  {#each SHAPES[name] as [d, paint], i (i)}<path {d} class={paint} class:round={ROUND.has(name)} class:dots={name === 'more'} />{/each}
</svg>

<style>
  .icon {
    display: block;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1;
    shape-rendering: crispEdges;
  }
  .round {
    shape-rendering: geometricPrecision;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .dots {
    stroke-width: 2;
  }
  .surface {
    fill: var(--surface-2);
  }
  .ink {
    fill: currentColor;
  }
</style>
