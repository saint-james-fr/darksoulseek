<script setup lang="ts">
import type { Density } from "./density";
import UiSegmentedControl, { type Segment } from "./UiSegmentedControl.vue";

const OPTIONS: readonly Segment<Density>[] = [
  { value: "comfortable", label: "Comfortable" },
  { value: "compact", label: "Compact" },
];

const model = defineModel<Density>({ required: true });
</script>

<template>
  <UiSegmentedControl v-model="model" label="Row density" :options="OPTIONS" />
</template>
