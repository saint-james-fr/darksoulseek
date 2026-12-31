import { mockCommands as installCommands } from "./bindings";

export { clearMocks } from "./transport";

type Invoke = (command: string, args?: unknown, options?: unknown) => Promise<unknown>;

/**
 * The generated command mocks, plus the shell's confirmation dialog: `window.confirm` answers it, asynchronously as
 * the real one does. A test spies on it; the audit page and the demo show the browser's own.
 */
export const mockCommands = (handlers?: Parameters<typeof installCommands>[0]): void => {
  installCommands(handlers);
  const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }).__TAURI_INTERNALS__;
  const answer = internals.invoke;
  internals.invoke = (command, args, options) =>
    command === "plugin:dialog|message"
      ? Promise.resolve()
          // eslint-disable-next-line no-alert -- stands in for the system dialog
          .then(() => window.confirm((args as { message: string }).message))
          .then((yes) => (yes ? "Ok" : "Cancel"))
      : answer(command, args, options);
};
