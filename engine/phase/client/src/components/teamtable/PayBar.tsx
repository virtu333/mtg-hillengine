import { tableOwnsPrompt } from "../../config/teamTable.ts";
import { dispatchAction } from "../../game/dispatch.ts";
import { useCanActForWaitingState } from "../../hooks/usePlayerId.ts";
import { useGameStore } from "../../stores/gameStore.ts";
import { manaCostToShards } from "../../viewmodel/costLabel.ts";
import { ManaSymbol } from "../mana/ManaSymbol.tsx";

/**
 * Paying for a spell or ability by hand on the team table (mtg-hillengine
 * fork). There is no payment window over the board: the player taps their own
 * lands, and the main button becomes Pay, with the mana still owed beside the
 * word, next to a Cancel pill. Pay taps whatever is still owed; Cancel (or
 * Esc) backs out of the cast. Convoke, improvise and delve keep Phase's
 * panel (see `promptOwner.ts`).
 */
export function usePayPrompt(): boolean {
  const waitingFor = useGameStore((s) => s.waitingFor);
  const canAct = useCanActForWaitingState();
  return canAct && waitingFor?.type === "ManaPayment" && tableOwnsPrompt(waitingFor);
}

/** Pay the rest of the cost and finish casting (the engine taps what is still owed). */
export function pay(): void {
  void dispatchAction({ type: "PassPriority" });
}

/** Back out of the cast; under fixed stops the lands tapped for it untap. */
export function cancelPayment(): void {
  void dispatchAction({ type: "CancelCast" });
}

/**
 * The mana the pool can't pay yet, as the engine publishes it: it shrinks as
 * lands are tapped and is gone once the pool covers the cost. Hidden from the
 * button's name, which stays "Pay".
 */
export function OwedMana() {
  const owed = useGameStore((s) => s.gameState?.derived?.pending_payment_unpaid_by_pool);
  const shards = owed ? manaCostToShards(owed) : [];
  if (shards.length === 0) return null;
  return (
    <span className="tt-owed" data-owed={shards.join(" ")} aria-hidden>
      {shards.map((shard, i) => (
        <ManaSymbol key={i} shard={shard} size="md" />
      ))}
    </span>
  );
}
