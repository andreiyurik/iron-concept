<script lang="ts">
  import { untrack } from 'svelte';
  import { apply, collect, type Bound } from './mimic';
  import type { TagState } from './types';

  type Ask = (command: string, value: number | boolean) => void;

  interface Props {
    svg: string;
    states: Record<string, TagState | null>;
    onask: Ask;
    interactive?: boolean;
    onrender?: (root: SVGSVGElement) => void;
  }

  let { svg, states, onask, interactive = true, onrender }: Props = $props();

  let host: HTMLDivElement;
  let problem = $state('');
  let commands = $state.raw(new Map<Element, NonNullable<Bound['command']>>());

  function parse(text: string): SVGSVGElement | null {
    const document = new DOMParser().parseFromString(text, 'image/svg+xml');
    return document.querySelector('parsererror') ? null : (document.documentElement as unknown as SVGSVGElement);
  }

  function arm(element: Element, command: NonNullable<Bound['command']>, armed: boolean): void {
    if (!armed) {
      for (const name of ['role', 'tabindex', 'aria-label']) element.removeAttribute(name);
      element.classList.remove('iron-command');
      return;
    }
    element.setAttribute('role', 'button');
    element.setAttribute('tabindex', '0');
    element.setAttribute('aria-label', `${command.name} = ${command.value}`);
    element.classList.add('iron-command');
  }

  $effect(() => {
    const root = parse(svg);
    if (!root) {
      problem = 'This mimic could not be displayed: the server sent markup the browser cannot read.';
      host.replaceChildren();
      commands = new Map();
      return;
    }
    problem = '';
    host.replaceChildren(root);
    const bounds = collect(root);
    commands = new Map(bounds.flatMap((b) => (b.command ? [[b.element, b.command] as const] : [])));
    const stop = $effect.root(() => {
      for (const bound of bounds) {
        const path = bound.tag ?? bound.quality;
        if (path !== null) $effect(() => apply(bound, states[path] ?? null));
      }
    });
    untrack(() => onrender?.(root));
    return stop;
  });

  $effect(() => {
    for (const [element, command] of commands) arm(element, command, interactive);
  });

  function commandAt(target: EventTarget | null): NonNullable<Bound['command']> | undefined {
    for (let at = target instanceof Element ? target : null; at && at !== host; at = at.parentElement) {
      const command = commands.get(at);
      if (command) return command;
    }
    return undefined;
  }

  function ask(target: EventTarget | null): void {
    if (!interactive) return;
    const command = commandAt(target);
    if (command) onask(command.name, command.value);
  }

  $effect(() => {
    const click = (e: MouseEvent) => ask(e.target);
    const key = (e: KeyboardEvent) => {
      if ((e.key !== 'Enter' && e.key !== ' ') || e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault();
      ask(e.target);
    };
    host.addEventListener('click', click);
    host.addEventListener('keydown', key);
    return () => {
      host.removeEventListener('click', click);
      host.removeEventListener('keydown', key);
    };
  });
</script>

{#if problem}<p class="banner fault-text" role="alert">{problem}</p>{/if}
<div class="mimic" bind:this={host} data-testid="mimic"></div>

<style>
  .mimic {
    overflow: auto;
    color: var(--text);
    fill: var(--text);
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
