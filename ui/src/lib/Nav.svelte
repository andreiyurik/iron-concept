<script lang="ts">
  import { href, type Route } from './route.svelte';
  import type { NavItem } from './screens';

  let { items, route }: { items: NavItem[]; route: Route } = $props();

  function current(item: NavItem): boolean {
    return item.screen === route.screen && item.param === (item.screen === 'area' ? route.param : '');
  }
</script>

<nav aria-label="Screens" data-testid="nav">
  {#each items as item (item.screen + item.param)}
    <a href={href(item.screen, item.param)} aria-current={current(item) ? 'page' : undefined} data-testid="nav-{item.screen}{item.param ? '-' + item.param : ''}">{item.label}</a>
  {/each}
</nav>

<style>
  nav {
    display: flex;
    flex-direction: column;
    width: 11rem;
    flex: none;
    overflow-y: auto;
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  a {
    padding: var(--space-2) var(--space-4);
    border-left: 4px solid transparent;
    border-bottom: 1px solid var(--line);
    color: var(--text);
    font-size: var(--text-sm);
    text-decoration: none;
  }
  a:hover {
    background: var(--surface-2);
  }
  a[aria-current='page'] {
    border-left-color: var(--text);
    background: var(--surface-2);
    font-weight: 700;
  }
  @media (max-width: 720px) {
    nav {
      flex-direction: row;
      width: auto;
      overflow: auto hidden;
      border-right: none;
      border-bottom: 1px solid var(--line);
    }
    a {
      border-left: none;
      border-bottom: 4px solid transparent;
      white-space: nowrap;
    }
    a[aria-current='page'] {
      border-bottom-color: var(--text);
    }
  }
</style>
