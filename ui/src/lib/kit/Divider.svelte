<script lang="ts">
  interface Props {
    vertical?: boolean;
  }

  let { vertical = false }: Props = $props();
</script>

<div class="divider" class:vertical role="separator" aria-orientation={vertical ? 'vertical' : 'horizontal'}></div>

<style>
  .divider {
    flex: none;
    align-self: stretch;
    height: 1px;
    background: var(--line);
  }
  .vertical {
    width: 1px;
    height: auto;
    margin: 0 var(--space-1);
  }
</style>
