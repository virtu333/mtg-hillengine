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

  // Outside review 2026-12-15: Ask before sacrificing -> By hand -> Auto came
  // back as plain automatic payment, dropping the sacrifice question.
  it("comes back from By hand to Ask before sacrificing", () => {
    usePreferencesStore.setState({ spellPaymentMode: "autoExceptSacrificialMana" });
    render(<PaymentMenuItem />);
    fireEvent.click(screen.getByRole("button", { name: "By hand" }));
    expect(usePreferencesStore.getState().spellPaymentMode).toBe("manual");
    fireEvent.click(screen.getByRole("button", { name: "Auto" }));
    expect(usePreferencesStore.getState().spellPaymentMode).toBe("autoExceptSacrificialMana");

    // Plain automatic payment chosen later is what Auto brings back after that.
    usePreferencesStore.getState().setSpellPaymentMode("auto");
    fireEvent.click(screen.getByRole("button", { name: "By hand" }));
    fireEvent.click(screen.getByRole("button", { name: "Auto" }));
    expect(usePreferencesStore.getState().spellPaymentMode).toBe("auto");
  });
});
