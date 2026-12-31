import { render, screen } from "@testing-library/vue";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { defineComponent, h } from "vue";

import UiDensityControl from "./UiDensityControl.vue";
import { readDensity, storeDensity, useDensity, type Density } from "./density";

const Host = defineComponent({
  setup() {
    const density = useDensity();
    return () =>
      h(UiDensityControl, {
        modelValue: density.value,
        "onUpdate:modelValue": (next: Density) => {
          density.value = next;
        },
      });
  },
});

it("is a named Comfortable | Compact radio group and saves the choice", async () => {
  localStorage.clear();
  render(Host);

  expect(screen.getByRole("radiogroup", { name: "Row density" })).toBeTruthy();
  expect(screen.getByRole("radio", { name: "Comfortable" }).getAttribute("aria-checked")).toBe("true");

  await userEvent.click(screen.getByRole("radio", { name: "Compact" }));

  expect(screen.getByRole("radio", { name: "Compact" }).getAttribute("aria-checked")).toBe("true");
  expect(localStorage.getItem("darksoulseek.list_density")).toBe("compact");
});

it("reads compact from storage on mount, whatever page mounts it", () => {
  localStorage.setItem("darksoulseek.list_density", "compact");
  render(Host);

  expect(screen.getByRole("radio", { name: "Compact" }).getAttribute("aria-checked")).toBe("true");
});

it("reads comfortable when storage is missing, empty or unreadable", () => {
  expect(readDensity(undefined)).toBe("comfortable");
  expect(readDensity(localStorage)).toBe("comfortable");
  localStorage.setItem("darksoulseek.list_density", "weird");
  expect(readDensity(localStorage)).toBe("comfortable");
  expect(
    readDensity({
      getItem: () => {
        throw new Error("denied");
      },
    }),
  ).toBe("comfortable");
});

it("does not fail a page when storage refuses to write", () => {
  expect(() => {
    storeDensity(
      {
        setItem: () => {
          throw new Error("denied");
        },
      },
      "compact",
    );
  }).not.toThrow();
});
