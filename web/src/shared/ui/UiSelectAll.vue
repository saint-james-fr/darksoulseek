<script setup lang="ts">
import UiCheckbox from "./UiCheckbox.vue";

/**
 * The head of a selectable list: one box over the rows' pick column that ticks every row shown. The gap is the
 * page's `densityVars`, so the label stays over the rows' art at both densities.
 */
defineProps<{ modelValue: boolean; indeterminate: boolean }>();
const emit = defineEmits<{ "update:modelValue": [on: boolean] }>();
</script>

<template>
  <div
    class="rows-head -mb-lg grid grid-cols-[2rem_minmax(0,1fr)] items-center gap-(--row-gap) border-b-[length:var(--border-hairline)] border-line py-xs text-callout text-fg-3 max-shell:grid-cols-[2.75rem_minmax(0,1fr)]"
  >
    <span class="pick flex justify-center">
      <UiCheckbox
        :model-value="modelValue"
        :indeterminate="indeterminate"
        label="Select every row"
        hide-label
        @update:model-value="(on) => emit('update:modelValue', on === true)"
      />
    </span>
    <span aria-hidden="true">Select all</span>
  </div>
</template>
