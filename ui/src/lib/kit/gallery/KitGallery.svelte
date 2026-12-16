<script lang="ts">
  import { href } from '../../route.svelte';
  import KitControls from './KitControls.svelte';
  import KitLayout from './KitLayout.svelte';

  interface Props {
    page: string;
  }

  let { page }: Props = $props();
</script>

<div class="gallery" data-chrome="engineering" data-testid="kit-page-{page || 'controls'}">
  <nav aria-label="Kit pages">
    <a href={href('kit')} aria-current={page === '' ? 'page' : undefined}>Controls</a>
    <a href={href('kit', 'layout')} aria-current={page === 'layout' ? 'page' : undefined}>Layout and feedback</a>
  </nav>
  {#if page === 'layout'}<KitLayout />{:else}<KitControls />{/if}
</div>

<style>
  .gallery {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-3);
    background: var(--bg);
  }
  nav {
    display: flex;
    gap: var(--space-4);
    font-size: var(--type-body);
  }
  a {
    color: var(--accent-text);
  }
  a[aria-current='page'] {
    color: var(--text);
    font-weight: var(--weight-semibold);
  }
</style>
