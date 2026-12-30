import { VueQueryPlugin } from "@tanstack/vue-query";
import { render, screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";

import { changeCredentials } from "@/app/auth";
import { createQueryClient } from "@/app/queries";
import { toasts } from "@/shared/ui/toast-store";

import ProfileSection from "./ProfileSection.vue";

vi.mock("@/app/auth", async (original) => ({
  ...(await original<object>()),
  authStatus: () => Promise.resolve({ username: "digger" }),
  changeCredentials: vi.fn(),
}));

const fill = async () => {
  const queryClient = createQueryClient();
  render(ProfileSection, { global: { plugins: [[VueQueryPlugin, { queryClient }]] } });
  await screen.findByText("digger");
  await userEvent.type(screen.getByLabelText("Current password"), "old password");
  await userEvent.type(screen.getByLabelText("New password"), "new password");
  await userEvent.type(screen.getByLabelText("Confirm password"), "new password");
  await userEvent.click(screen.getByRole("button", { name: "Save account" }));
};

it("says a wrong current password on its own field, until it is typed again", async () => {
  vi.mocked(changeCredentials).mockResolvedValue("wrong");
  await fill();

  const field = screen.getByLabelText("Current password");
  await vi.waitFor(() => {
    expect(field.getAttribute("aria-invalid")).toBe("true");
  });
  const described = document.getElementById(field.getAttribute("aria-describedby") ?? "");
  expect(described?.textContent).toContain("The current password is wrong.");

  await userEvent.type(field, "2");
  expect(screen.queryByText("The current password is wrong.")).toBeNull();
});

it("confirms new credentials, which nothing on the page shows", async () => {
  vi.mocked(changeCredentials).mockResolvedValue("ok");
  await fill();

  await vi.waitFor(() => {
    expect(toasts.value).toMatchObject([
      {
        tone: "success",
        title: "Account saved",
        description: "Use the new credentials the next time you sign in.",
      },
    ]);
  });
});
