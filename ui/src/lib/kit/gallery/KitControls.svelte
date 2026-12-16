<script lang="ts">
  import ButtonsSpecimen from './ButtonsSpecimen.svelte';
  import FieldsSpecimen from './FieldsSpecimen.svelte';
  import NavigationSpecimen from './NavigationSpecimen.svelte';
  import Specimen from './Specimen.svelte';
  import SwitchesSpecimen from './SwitchesSpecimen.svelte';
</script>

<Specimen title="Button, IconButton" note="primary, secondary, ghost; 24, 32, 40 px"><ButtonsSpecimen /></Specimen>
<Specimen title="TextField, NumberField, Select" note="rest, hover, focus, invalid, disabled"><FieldsSpecimen /></Specimen>
<Specimen title="Checkbox, Toggle, SegmentedControl"><SwitchesSpecimen /></Specimen>
<Specimen title="Tabs, Menu"><NavigationSpecimen /></Specimen>
