import { shallowRef } from "vue";

export type ToastTone = "success" | "error" | "warning" | "info";

export type ToastAction = { label: string; run: () => void };

/** How long a toast stays, in milliseconds; `persistent` stays until it is dismissed or replaced. */
export type ToastDuration = number | "persistent";

export type ToastContent = {
  key: string;
  tone: ToastTone;
  title: string;
  description?: string | undefined;
  action?: ToastAction | undefined;
  duration?: ToastDuration | undefined;
  /** The work this toast is about is still running. */
  pending?: boolean | undefined;
};

/** `id` is the card's place in the stack, kept when a toast is replaced; `revision` changes with every message. */
type Toast = ToastContent & { id: number; revision: number };

/** Why the countdowns are stopped. Each reason starts and ends on its own. */
type Hold = "hover" | "focus" | "hidden";

const MAX_VISIBLE = 3;

const LIFETIME: Record<ToastTone, ToastDuration> = {
  success: 4_000,
  info: 5_000,
  warning: 8_000,
  error: "persistent",
};

/** A toast that offers something to press stays long enough to reach it. */
const ACTION_LIFETIME = 10_000;

/** Oldest first. Module state on purpose: a result outlives the page that asked for it. */
export const toasts = shallowRef<readonly Toast[]>([]);

type Countdown = { left: number; since: number; timer: number | undefined };
const countdowns = new Map<string, Countdown>();
const holds = new Set<Hold>();
let counter = 0;

const start = (key: string, countdown: Countdown) => {
  countdown.since = performance.now();
  countdown.timer = window.setTimeout(() => {
    dismissToast(key);
  }, countdown.left);
};

const stop = (countdown: Countdown) => {
  window.clearTimeout(countdown.timer);
  countdown.timer = undefined;
};

const forget = (key: string) => {
  const countdown = countdowns.get(key);
  if (countdown) {
    stop(countdown);
    countdowns.delete(key);
  }
};

const lifetime = ({ tone, duration, action }: ToastContent): ToastDuration => {
  const wanted = duration ?? LIFETIME[tone];
  return wanted === "persistent" || action === undefined ? wanted : Math.max(wanted, ACTION_LIFETIME);
};

export const dismissToast = (key: string) => {
  forget(key);
  if (toasts.value.some((toast) => toast.key === key)) {
    toasts.value = toasts.value.filter((toast) => toast.key !== key);
  }
};

/** Shows a toast, or gives the one with this key its new message where it stands. */
export const showToast = (content: ToastContent) => {
  const { key } = content;
  forget(key);
  counter += 1;
  const current = toasts.value.find((toast) => toast.key === key);
  const next: Toast = { ...content, id: current?.id ?? counter, revision: counter };
  if (current) {
    toasts.value = toasts.value.map((toast) => (toast === current ? next : toast));
  } else {
    // Something that would have left on its own makes room before something the user has yet to read.
    const crowded = toasts.value.length >= MAX_VISIBLE;
    const leaving = crowded
      ? (toasts.value.find((toast) => countdowns.has(toast.key)) ?? toasts.value[0])
      : undefined;
    if (leaving) {
      forget(leaving.key);
    }
    toasts.value = [...toasts.value.filter((toast) => toast !== leaving), next];
  }
  const lasts = lifetime(content);
  if (lasts !== "persistent") {
    const countdown: Countdown = { left: lasts, since: 0, timer: undefined };
    countdowns.set(key, countdown);
    if (holds.size === 0) {
      start(key, countdown);
    }
  }
};

export const holdToasts = (reason: Hold) => {
  if (holds.size === 0) {
    const now = performance.now();
    for (const countdown of countdowns.values()) {
      stop(countdown);
      countdown.left = Math.max(0, countdown.left - (now - countdown.since));
    }
  }
  holds.add(reason);
};

export const releaseToasts = (reason: Hold) => {
  if (holds.delete(reason) && holds.size === 0) {
    for (const [key, countdown] of countdowns) {
      start(key, countdown);
    }
  }
};

/** An empty stack with nothing held. For tests: the app only ever starts this way. @internal */
export const resetToasts = () => {
  for (const key of [...countdowns.keys()]) {
    forget(key);
  }
  holds.clear();
  toasts.value = [];
};
