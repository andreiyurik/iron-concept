<script lang="ts">
  import { href, type Route } from './route.svelte';
  import type { NavItem } from './screens';

  let { items, route }: { items: NavItem[]; route: Route } = $props();

  function current(item: NavItem): boolean {
    return item.screen === route.screen && item.param === (item.screen === 'area' || item.screen === 'dashboard' ? route.param.split('/')[0] : '');
  }

  function startsGroup(index: number): string {
    const item = items[index];
    const before = items[index - 1];
    if (item.screen === 'dashboard' && before?.screen !== 'dashboard') return 'Dashboards';
    if (item.screen === 'area' && before?.screen !== 'area') return 'Areas';
    if (item.screen !== 'area' && item.screen !== 'overview' && before?.screen === 'area') return 'Screens';
    return '';
  }
</script>

<nav aria-label="Screens" data-testid="nav">
  {#each items as item, index (item.screen + item.param)}
    {#if startsGroup(index)}<span class="group">{startsGroup(index)}</span>{/if}
    <a class="k-focusable" href={href(item.screen, item.param)} aria-current={current(item) ? 'page' : undefined} data-testid="nav-{item.screen}{item.param ? '-' + item.param : ''}">{item.label}</a>
  {/each}
</nav>

<style>
  nav {
    display: flex;
    flex-direction: column;
    gap: var(--space-0);
    width: 12rem;
    flex: none;
    padding: var(--space-2);
    overflow-y: auto;
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  .group {
    padding: var(--space-3) var(--space-2) var(--space-1);
    color: var(--muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  a {
    display: flex;
    align-items: center;
    min-height: var(--control-md);
    padding: 0 var(--space-2);
    border-left: 2px solid transparent;
    border-radius: var(--radius-xs);
    color: var(--text);
    font-size: var(--type-body);
    text-decoration: none;
  }
  a:hover {
    background: var(--hover);
  }
  a[aria-current='page'] {
    border-left-color: var(--text);
    background: var(--pressed);
    font-weight: var(--weight-bold);
  }
  @media (max-width: 720px) {
    nav {
      flex-direction: row;
      align-items: center;
      width: auto;
      overflow: auto hidden;
      border-right: none;
      border-bottom: 1px solid var(--line);
    }
    .group {
      display: none;
    }
    a {
      border-left: none;
      border-bottom: 2px solid transparent;
      white-space: nowrap;
    }
    a[aria-current='page'] {
      border-bottom-color: var(--text);
    }
  }
</style>
