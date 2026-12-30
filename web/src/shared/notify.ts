import { errorMessage } from "@/shared/ipc";
import {
  dismissToast,
  showToast,
  type ToastAction,
  type ToastDuration,
  type ToastTone,
} from "@/shared/ui/toast-store";

type NotifyOptions = {
  description?: string | undefined;
  /** A toast with the same key is replaced where it stands, and its time starts again. */
  key?: string | undefined;
  duration?: ToastDuration | undefined;
  action?: ToastAction | undefined;
};

type Message = string | (Omit<NotifyOptions, "key"> & { title: string });
type Settled<Value> = Message | ((value: Value) => Message);

const raise = (tone: ToastTone, title: string, options: NotifyOptions = {}) => {
  // Without a key of its own, the same message twice is one toast.
  const key = options.key ?? [tone, title, options.description ?? ""].join("\n");
  showToast({ ...options, key, tone, title });
};

const read = <Value>(message: Settled<Value>, value: Value) => {
  const said = typeof message === "function" ? message(value) : message;
  return typeof said === "string" ? { title: said } : said;
};

/**
 * The one way to tell the user how an action ended. A field to correct, a page that could not load and work still
 * running are said in the page instead: see "When to use what" in docs/design-system.md.
 */
export const notify = {
  success: (title: string, options?: NotifyOptions) => {
    raise("success", title, options);
  },
  error: (title: string, options?: NotifyOptions) => {
    raise("error", title, options);
  },
  warning: (title: string, options?: NotifyOptions) => {
    raise("warning", title, options);
  },
  info: (title: string, options?: NotifyOptions) => {
    raise("info", title, options);
  },

  /** A refused command: the title says what did not happen, the backend's own words say why. */
  failure: (title: string, error: unknown, options?: Omit<NotifyOptions, "description">) => {
    raise("error", title, { ...options, description: errorMessage(error) });
  },

  /** One toast for work that outlives the page: it says the work is running, then how it ended. */
  promise: <Value>(
    work: Promise<Value>,
    text: { pending: string; success: Settled<Value>; error: Settled<unknown> },
    options: { key?: string } = {},
  ) => {
    const key = options.key ?? text.pending;
    showToast({ key, tone: "info", title: text.pending, duration: "persistent", pending: true });
    work.then(
      (value) => {
        const { title, ...rest } = read(text.success, value);
        raise("success", title, { ...rest, key });
      },
      (error: unknown) => {
        const { title, ...rest } = read(text.error, error);
        raise("error", title, { description: errorMessage(error), ...rest, key });
      },
    );
  },

  dismiss: dismissToast,
};
