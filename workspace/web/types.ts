import type { CardInfo } from '../shared/cards.ts';
import type { DiffLine, Entry } from '../shared/decklist.ts';
import type { Issue } from '../shared/legality.ts';
import type { GuideResult } from '../shared/guide.ts';
import type { Deck, DeckVersion, Guide } from '../shared/model.ts';

export type { CardInfo, Entry, Issue };
export type * from '../shared/model.ts';

export interface DeckSummary extends Deck {
  latest?: { id: string; number: number; checksum: string; createdAt: string; mainCount: number; sideCount: number; errors: number; firstIssue?: string; gaps?: string[] };
  matchesOnLatest: number;
  /** Colors of the main line's nonland cards, with how many cards carry each. */
  colors?: DeckColor[];
  /** The card that stands for the deck, with its image. */
  picture?: { name: string; image: string };
  /** Cards in the main line's newest list: [name, main copies, side copies]. */
  cards?: [string, number, number][];
  /** Newest version of each variant. */
  variants?: { id: string; number: number; name: string; gaps?: string[] }[];
}
export interface DeckColor { color: string; cards: number }
export interface WLD { w: number; l: number; d: number }
export interface VersionView extends DeckVersion { checksum: string; mainCount: number; sideCount: number; issues: Issue[]; gaps?: { name: string; why: string }[]; diff: DiffLine[] }
export interface DeckFinal { id: string; versionId: string; event: string; eventId?: string; pilot: string }
export interface DeckDetail { deck: Deck; versions: VersionView[]; guides: { id: string; deckVersionId: string; frozen: boolean; updatedAt: string }[]; records: Record<string, WLD>; finals: DeckFinal[]; colors: DeckColor[]; picture?: { name: string; image: string }; cards: Record<string, CardInfo> }
export interface VersionRef { id: string; deckId: string; number: number; variant?: string; deckName: string; kind: 'ours' | 'gauntlet'; focus: boolean; format?: string; checksum: string; latest: boolean }
export interface GuideView extends Guide { deck?: { id: string; name: string }; version?: { id: string; number: number }; stale: boolean; compiled: GuideResult | null }
