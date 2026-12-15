import type { WaitingFor } from "../../adapter/types.ts";

/**
 * What the player resolving a spell or ability is deciding, in a few words,
 * for the seat that waits ("choosing 2 of 5"). At a paper table the card being
 * resolved sits in front of both players and everyone knows what is being
 * picked; only the hidden cards stay hidden. Reads the prompt's public shape.
 */
export function choiceSummary(waitingFor: WaitingFor | null | undefined): string | null {
  if (!waitingFor) return null;
  switch (waitingFor.type) {
    case "Priority":
      return null;
    case "DigChoice": {
      const { keep_count, up_to, cards } = waitingFor.data;
      return `choosing ${up_to ? "up to " : ""}${keep_count} of ${cards.length}`;
    }
    case "SearchChoice":
      return "searching their library";
    case "ScryChoice":
      return `scrying ${waitingFor.data.cards.length}`;
    case "SurveilChoice":
      return `surveilling ${waitingFor.data.cards.length}`;
    case "DiscardChoice":
      return `choosing ${waitingFor.data.up_to ? "up to " : ""}${waitingFor.data.count} to discard`;
    case "ChooseFromZoneChoice":
      return `choosing ${waitingFor.data.up_to ? "up to " : ""}${waitingFor.data.count}`;
    case "UnlessPayment":
      return "deciding whether to pay";
    case "TopOrBottomChoice":
      return "choosing top or bottom";
    case "ManifestDreadChoice":
      return "manifesting dread";
    default:
      return "making a choice";
  }
}
