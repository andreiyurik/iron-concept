<script lang="ts">
  import { link } from './link.svelte';
</script>

{link.blind ? 'Alarms not known: no live data' : 'No outstanding alarms'}
