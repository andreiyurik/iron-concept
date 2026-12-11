<script lang="ts">
  import { apply, collect, type Bound } from './mimic';
  import type { TagState } from './types';

  type Ask = (command: string, value: number | boolean) => void;

  let { svg, states, onask }: { svg: string; states: Record<string, TagState | null>; onask: Ask } = $props();

  let host: HTMLDivElement;
  let problem = $state('');

  function parse(text: string): SVGSVGElement | null {
    const document = new DOMParser().parseFromString(text, 'image/svg+xml');
    return document.querySelector('parsererror') ? null : (document.documentElement as unknown as SVGSVGElement);
  }

  const commands = new Map<Element, NonNullable<Bound['command']>>();

  function arm(element: Element, command: NonNullable<Bound['command']>): void {
    element.setAttribute('role', 'button');
    element.setAttribute('tabindex', '0');
    element.setAttribute('aria-label', `${command.name} = ${command.value}`);
    element.classList.add('iron-command');
    commands.set(element, command);
  }

  $effect(() => {
    const root = parse(svg);
    if (!root) {
      problem = 'This mimic could not be displayed: the server sent markup the browser cannot read.';
      host.replaceChildren();
      return;
    }
    problem = '';
    host.replaceChildren(root);
    const bounds = collect(root);
    commands.clear();
    for (const bound of bounds) if (bound.command) arm(bound.element, bound.command);
    const stop = $effect.root(() => {
      for (const bound of bounds) {
        const path = bound.tag ?? bound.quality;
        if (path !== null) $effect(() => apply(bound, states[path] ?? null));
      }
    });
    return stop;
  });

  function ask(target: EventTarget | null): void {
    const element = (target as Element | null)?.closest('.iron-command');
    const command = element ? commands.get(element) : undefined;
    if (command) onask(command.name, command.value);
  }
</script>

{#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
  class="mimic"
  bind:this={host}
  data-testid="mimic"
  onclick={(e) => ask(e.target)}
  onkeydown={(e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    ask(e.target);
  }}
></div>

<style>
  .mimic {
    overflow: auto;
  }
  .mimic :global(svg) {
    display: block;
    width: 100%;
    height: auto;
    max-height: 75vh;
  }
  .mimic :global(.iron-command) {
    cursor: pointer;
  }
  .mimic :global(.iron-command:focus-visible) {
    outline: 2px solid var(--text);
    outline-offset: 2px;
  }
  .mimic :global([data-quality='BAD']),
  .mimic :global([data-quality='UNKNOWN']) {
    fill: var(--fault) !important;
    stroke: var(--fault);
    stroke-dasharray: 4 3;
  }
  .mimic :global([data-quality='UNCERTAIN']) {
    stroke: var(--fault);
    stroke-dasharray: 2 2;
  }
  .mimic :global(text[data-quality]),
  .mimic :global(tspan[data-quality]) {
    stroke: none;
  }
  .mimic :global(.fill-green-500) {
    fill: #22c55e !important;
  }
  .mimic :global(.fill-red-500) {
    fill: #ef4444 !important;
  }
  .mimic :global(.fill-amber-500) {
    fill: #f59e0b !important;
  }
  .mimic :global(.fill-gray-400) {
    fill: #9ca3af !important;
  }
  .mimic :global(.iron-animate-spin) {
    animation: iron-spin 1s linear infinite;
    transform-box: fill-box;
    transform-origin: center;
  }
  .mimic :global(.iron-animate-pulse) {
    animation: iron-pulse 1s ease-in-out infinite;
  }
  .mimic :global(.iron-animate-flow) {
    stroke-dasharray: 8 4;
    animation: iron-flow 0.6s linear infinite;
  }
  @keyframes iron-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes iron-pulse {
    50% {
      opacity: 0.4;
    }
  }
  @keyframes iron-flow {
    to {
      stroke-dashoffset: -12;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .mimic :global([class*='iron-animate-']) {
      animation: none;
    }
  }
</style>
