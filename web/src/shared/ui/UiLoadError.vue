<script setup lang="ts">
import UiButton from "./UiButton.vue";
import UiEmptyState from "./UiEmptyState.vue";

/** A page that could not read its data: what failed, and the way to ask again without leaving the page. */
withDefaults(defineProps<{ title: string; body?: string }>(), { body: "The app could not read its data." });

const emit = defineEmits<{ retry: [] }>();
</script>

<template>
  <UiEmptyState icon="alert" role="alert" :title="title" :body="body">
    <UiButton icon="refresh" @click="emit('retry')">Try again</UiButton>
  </UiEmptyState>
</template>
