import { waitFor } from "@testing-library/vue";
import { vi } from "vitest";

/**
 * How the user answers every "Are you sure?" from now on. `asked` resolves with the first question once it was
 * answered and whatever the answer set off was sent, so a test can tell "nothing was sent" from "not yet".
 */
export const answerQuestions = (yes: boolean) => {
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(yes);
  confirm.mockClear();
  return {
    confirm,
    asked: async () => {
      await waitFor(() => {
        if (confirm.mock.calls.length === 0) {
          throw new Error("no question was asked");
        }
      });
      await new Promise((resolve) => setTimeout(resolve, 0));
      return confirm.mock.calls[0]?.[0] ?? "";
    },
  };
};
