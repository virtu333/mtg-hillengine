import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { usePreferencesStore } from "../../../stores/preferencesStore.ts";
import { PaymentMenuItem } from "../PaymentMenuItem.tsx";

afterEach(cleanup);

describe("the menu's Pay mana switch", () => {
  it("switches between tapping lands by hand and automatic payment", () => {
    usePreferencesStore.setState({ spellPaymentMode: "manual" });
    render(<PaymentMenuItem />);
    expect(screen.getByRole("button", { name: "By hand" }).getAttribute("aria-pressed")).toBe("true");

    fireEvent.click(screen.getByRole("button", { name: "Auto" }));
    expect(usePreferencesStore.getState().spellPaymentMode).toBe("auto");
    expect(screen.getByRole("button", { name: "Auto" }).getAttribute("aria-pressed")).toBe("true");

    fireEvent.click(screen.getByRole("button", { name: "By hand" }));
    expect(usePreferencesStore.getState().spellPaymentMode).toBe("manual");
  });

  it("shows Ask before sacrificing as Auto and keeps it", () => {
    usePreferencesStore.setState({ spellPaymentMode: "autoExceptSacrificialMana" });
    render(<PaymentMenuItem />);
    expect(screen.getByRole("button", { name: "Auto" }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Auto" }));
    expect(usePreferencesStore.getState().spellPaymentMode).toBe("autoExceptSacrificialMana");
  });
});
