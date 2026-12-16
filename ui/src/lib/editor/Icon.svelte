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
    | 'unlock'
    | 'text'
    | 'rect'
    | 'ellipse'
    | 'line';

  type Paint = 'none' | 'surface' | 'ink' | 'dash';

  const SHAPES: Record<IconName, [string, Paint][]> = {
    'align-left': [['M2.75 1.5V14.5M5.75 3.75H13.25V6.75H5.75ZM5.75 9.25H10.25V12.25H5.75Z', 'none']],
    'align-centre': [['M8 1V15M3.75 3.75H12.25V6.75H3.75ZM5.75 9.25H10.25V12.25H5.75Z', 'none']],
    'align-right': [['M13.25 1.5V14.5M2.75 3.75H10.25V6.75H2.75ZM5.75 9.25H10.25V12.25H5.75Z', 'none']],
    'align-top': [['M1.5 2.75H14.5M3.75 5.75H6.75V13.25H3.75ZM9.25 5.75H12.25V10.25H9.25Z', 'none']],
    'align-middle': [['M1 8H15M3.75 3.75H6.75V12.25H3.75ZM9.25 5.75H12.25V10.25H9.25Z', 'none']],
    'align-bottom': [['M1.5 13.25H14.5M3.75 2.75H6.75V10.25H3.75ZM9.25 5.75H12.25V10.25H9.25Z', 'none']],
    'distribute-x': [['M1.75 2V14M14.25 2V14M5.75 4.75H10.25V11.25H5.75Z', 'none']],
    'distribute-y': [['M2 1.75H14M2 14.25H14M4.75 5.75H11.25V10.25H4.75Z', 'none']],
    front: [['M2 2.25H14M8 14.5V5.5M4.5 9 8 5.5 11.5 9', 'none']],
    forward: [['M8 14V3M4.5 6.5 8 3 11.5 6.5', 'none']],
    backward: [['M8 2V13M4.5 9.5 8 13 11.5 9.5', 'none']],
    back: [['M2 13.75H14M8 1.5V10.5M4.5 7 8 10.5 11.5 7', 'none']],
    group: [['M1.75 1.75H14.25V14.25H1.75Z', 'none'], ['M4.25 4.25H7.75V7.75H4.25ZM8.25 8.25H11.75V11.75H8.25Z', 'ink']],
    ungroup: [['M1.75 1.75H6.25V6.25H1.75ZM9.75 9.75H14.25V14.25H9.75Z', 'ink'], ['M9.75 1.75H14.25V6.25M1.75 9.75V14.25H6.25', 'dash']],
    duplicate: [['M1.75 4.75H11.25V14.25H1.75ZM4.75 4.75V1.75H14.25V11.25H11.25', 'none']],
    delete: [['M1.5 3.75H14.5M5.75 3.75V1.75H10.25V3.75M3.5 3.75L4.5 14.25H11.5L12.5 3.75M6.5 6.5V11.5M9.5 6.5V11.5', 'none']],
    grid: [['M1.75 1.75H14.25V14.25H1.75ZM6 1.75V14.25M10 1.75V14.25M1.75 6H14.25M1.75 10H14.25', 'none']],
    'zoom-in': [['M6.75 1.75A5 5 0 1 0 6.76 1.75ZM10.5 10.5L14.5 14.5M4.25 6.75H9.25M6.75 4.25V9.25', 'none']],
    'zoom-out': [['M6.75 1.75A5 5 0 1 0 6.76 1.75ZM10.5 10.5L14.5 14.5M4.25 6.75H9.25', 'none']],
    'zoom-fit': [['M1.75 5.5V1.75H5.5M10.5 1.75H14.25V5.5M14.25 10.5V14.25H10.5M5.5 14.25H1.75V10.5', 'none']],
    more: [['M3 8H3.01M8 8H8.01M13 8H13.01', 'none']],
    eye: [['M1 8C3 4.5 5.5 3 8 3S13 4.5 15 8C13 11.5 10.5 13 8 13S3 11.5 1 8ZM8 5.75A2.25 2.25 0 1 0 8.01 5.75Z', 'none']],
    'eye-off': [['M1 8C3 4.5 5.5 3 8 3S13 4.5 15 8C13 11.5 10.5 13 8 13S3 11.5 1 8ZM2.5 13.5L13.5 2.5', 'none']],
    lock: [['M3.25 7.25H12.75V14.25H3.25ZM5.25 7.25V5A2.75 2.75 0 0 1 10.75 5V7.25', 'none']],
    unlock: [['M3.25 7.25H12.75V14.25H3.25ZM5.25 7.25V5A2.75 2.75 0 0 1 10.75 5', 'none']],
    text: [['M2.75 3.25H13.25M8 3.25V13.25M5.75 13.25H10.25', 'none']],
    rect: [['M1.75 3.75H14.25V12.25H1.75Z', 'none']],
    ellipse: [['M8 3.75C11.45 3.75 14.25 5.65 14.25 8S11.45 12.25 8 12.25 1.75 10.35 1.75 8 4.55 3.75 8 3.75Z', 'none']],
    line: [['M2.25 13.75L13.75 2.25', 'none']],
  };

  const ROUND = new Set<IconName>(['line', 'ellipse', 'zoom-in', 'zoom-out', 'more', 'eye', 'eye-off', 'lock', 'unlock', 'front', 'forward', 'backward', 'back']);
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
    stroke-width: 1.5;
    stroke-linejoin: round;
  }
  .round {
    shape-rendering: geometricPrecision;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .dots {
    stroke-width: 2.25;
  }
  .dash {
    stroke-dasharray: 1.5 1.5;
  }
  .surface {
    fill: var(--surface-2);
  }
  .ink {
    fill: currentColor;
  }
</style>
