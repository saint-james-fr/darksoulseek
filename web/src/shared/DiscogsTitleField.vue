<script setup lang="ts">
import { useQuery } from "@tanstack/vue-query";
import { computed, ref, shallowRef, watch } from "vue";

import { discogsMatchLine } from "@/shared/discogs-match-line";
import { discogsQuestion, type DiscogsQuestion } from "@/shared/discogs-question";
import { commands, errorMessage, type MatchDto } from "@/shared/ipc";
import UiChoiceCard from "@/shared/ui/UiChoiceCard.vue";
import UiCover from "@/shared/ui/UiCover.vue";
import UiTextField from "@/shared/ui/UiTextField.vue";

/**
 * The release title field, with Discogs under it.
 *
 * Linking is opt-in and happens only on the release title: the artist makes it more precise (Discogs matches
 * "Broadcast Tender Buttons" better than "tender"), and a track field has no business listing releases. Picking a hit
 * is never required — the typed words are a valid search on their own. A pasted Discogs release link names one
 * release, so that release is fetched and picked without a list.
 */
const props = defineProps<{
  modelValue: string;
  /** What the artist field says, so the lookup is "artist title" rather than the title alone. */
  artist: string;
  /** The link already chosen. While one is set the list stays closed, unless `browse`: the user is not searching for another. */
  selected: MatchDto | null;
  disabled?: boolean;
  /**
   * Naming the release is the whole task (an orphan folder), not one field of a search: the hits show without the
   * focus, and a pick stays open to change, shown as a card under the field.
   */
  browse?: boolean;
}>();

const emit = defineEmits<{
  "update:modelValue": [value: string];
  select: [match: MatchDto];
}>();

const wrapper = ref<HTMLElement | null>(null);
/** The user has not sent the list away; it also needs hits to show. */
const listing = ref(props.browse);
const active = ref(-1);

/** The text in the field. Typing is echoed up; picking a hit is not, or it would look like the user edited it. */
const draft = ref(props.modelValue);
watch(
  () => props.modelValue,
  (value) => {
    draft.value = value;
  },
);

const question = computed(() => discogsQuestion(props.artist, draft.value));

/** Small pause so a lookup runs once the user stops typing, not once per letter. */
const asked = shallowRef<DiscogsQuestion | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;
watch(
  question,
  (value) => {
    if (timer !== undefined) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      asked.value = value;
    }, 250);
  },
  { immediate: true },
);

const ask = async (about: DiscogsQuestion | null): Promise<MatchDto[]> => {
  switch (about?.kind) {
    case "release":
      return [await commands.fetchDiscogsRelease(about.id)];
    case "words":
      return commands.searchDiscogs(about.words, 6);
    case undefined:
      return [];
    default: {
      const unhandled: never = about;
      return unhandled;
    }
  }
};

const choosing = computed(() => props.browse || props.selected === null);
const answer = useQuery({
  queryKey: computed(() => ["discogs-title", asked.value] as const),
  queryFn: async ({ queryKey: [, about] }) => ({ about, releases: await ask(about) }),
  enabled: computed(() => !props.disabled && choosing.value && asked.value !== null),
  staleTime: 60_000,
  retry: false,
});

const hits = computed(() => (answer.data.value?.about?.kind === "words" ? answer.data.value.releases : []));
const open = computed(() => listing.value && choosing.value && hits.value.length > 0);

const choose = (match: MatchDto) => {
  draft.value = match.title;
  active.value = -1;
  listing.value = false;
  emit("select", match);
};

/**
 * The release the link in the field names. The answer says what it is about: the query still holds the previous one for
 * a moment after the question changes, and picking that would link another release.
 */
const named = computed(() => {
  const found = answer.data.value;
  return question.value?.kind === "release" &&
    found?.about?.kind === "release" &&
    found.about.id === question.value.id
    ? found.releases[0]
    : undefined;
});
watch(named, (release) => {
  if (release !== undefined) {
    choose(release);
  }
});

/** The link in the field is the one being fetched, or the one that could not be. */
const following = computed(() => asked.value?.kind === "release" && asked.value === question.value);
const linkError = computed(() =>
  following.value && answer.error.value !== null ? errorMessage(answer.error.value) : undefined,
);

const onInput = (value: string) => {
  draft.value = value;
  active.value = -1;
  listing.value = true;
  emit("update:modelValue", value);
};

const onFocus = () => {
  if (!props.browse) {
    listing.value = true;
  }
};

const onKeydown = (event: KeyboardEvent) => {
  switch (event.key) {
    case "ArrowDown":
      if (!open.value) {
        return;
      }
      event.preventDefault();
      active.value = (active.value + 1) % hits.value.length;
      break;
    case "ArrowUp":
      if (!open.value) {
        return;
      }
      event.preventDefault();
      active.value = active.value <= 0 ? hits.value.length - 1 : active.value - 1;
      break;
    case "Enter": {
      const hit = hits.value[active.value];
      if (open.value && hit !== undefined) {
        event.preventDefault();
        choose(hit);
      }
      break;
    }
    case "Escape":
      listing.value = false;
      active.value = -1;
      break;
    default:
      break;
  }
};

const onFocusOut = (event: FocusEvent) => {
  const next = event.relatedTarget;
  if (next instanceof Node && wrapper.value?.contains(next) === true) {
    return;
  }
  listing.value = false;
};
</script>

<template>
  <div class="link-field" @focusout="onFocusOut">
    <div ref="wrapper" class="field">
      <UiTextField
        :model-value="draft"
        type="text"
        icon="album"
        size="sm"
        label="Release title"
        hide-label
        placeholder="Release title"
        :error="linkError"
        :disabled="disabled"
        autocomplete="off"
        @update:model-value="onInput"
        @focus="onFocus"
        @keydown="onKeydown"
      />
      <ul v-if="open" class="matches" role="listbox" aria-label="Discogs releases">
        <li v-for="(match, index) in hits" :key="match.discogs" class="match-item" role="presentation">
          <UiChoiceCard
            role="option"
            :title="`${match.artist} — ${match.title}`"
            :meta="discogsMatchLine(match) || undefined"
            :selected="index === active || selected?.discogs === match.discogs"
            :aria-selected="index === active"
            @select="choose(match)"
            @mousedown.prevent
          >
            <template #leading>
              <UiCover :url="match.thumbUrl" size="sm" />
            </template>
          </UiChoiceCard>
        </li>
      </ul>
      <p v-else-if="following && answer.isFetching.value" class="matches" role="status">
        Getting the release from Discogs…
      </p>
    </div>
    <UiChoiceCard
      v-if="browse && selected && !open"
      :title="`${selected.artist} — ${selected.title}`"
      :meta="discogsMatchLine(selected) || undefined"
      selected
    >
      <template #leading>
        <UiCover :url="selected.thumbUrl" size="sm" />
      </template>
    </UiChoiceCard>
  </div>
</template>

<style scoped>
.link-field {
  display: grid;
  gap: var(--space-sm);
  min-width: 0;
}

.field {
  position: relative;
  min-width: 0;
}

.matches {
  position: absolute;
  inset-inline: 0;
  inset-block-start: calc(100% + var(--space-2xs));
  z-index: var(--z-overlay);
  display: grid;
  gap: var(--space-xs);
  max-height: 22rem;
  margin: 0;
  padding: var(--space-xs);
  overflow-y: auto;
  border: var(--border-hairline) solid var(--color-line);
  border-radius: var(--radius-md);
  background-color: var(--color-panel);
  box-shadow: var(--shadow-overlay);
  list-style: none;
}

.match-item {
  margin: 0;
  padding: 0;
}
</style>
