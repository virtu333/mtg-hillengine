import { runtimeConfigValue } from "../config/runtimeConfig";
import { TEAM_FORMAT, TEAM_FORMATS, teamDecksFeedId } from "../config/teamMode";
import type { FeedSource } from "../types/feed";

/** A same-origin path or an absolute http(s) URL. */
function isFeedUrl(value: string): boolean {
  if (value.startsWith("/") && !value.startsWith("//")) return true;
  try {
    const url = new URL(value);
    return url.protocol === "https:" || url.protocol === "http:";
  } catch {
    return false;
  }
}

/**
 * The team feed's address for a format: the configured one for Standard, and
 * beside it with the format in the name for the others
 * (/feeds/team.json -> /feeds/team-modern.json). deploy/phase/30-team-auth.sh
 * serves each.
 */
export function teamFeedUrl(base: string, format: string): string {
  if (format === TEAM_FORMAT) return base;
  const suffix = `-${format.toLowerCase()}`;
  const [path, query = ""] = base.split(/(?=\?)/);
  const named = /\.json$/.test(path) ? path.replace(/\.json$/, `${suffix}.json`) : `${path}${suffix}`;
  return `${named}${query}`;
}

/**
 * The deployment's own team decks, one feed per format, when its `/config.js`
 * names a feed for them. Listed as "bundled" so they are fetched on every
 * start, like the deployment's other feeds, and a deck the team edits shows up
 * without waiting a day. Served under /feeds/ so the service worker treats
 * them like the others (network first).
 */
function teamDecksSource(): FeedSource[] {
  const url = runtimeConfigValue("teamDecksUrl", isFeedUrl);
  if (!url) return [];
  return TEAM_FORMATS.map((format) => ({
    id: teamDecksFeedId(format),
    name: format === TEAM_FORMAT ? "Team Decks" : `Team Decks · ${format}`,
    description: "Decks registered in the team workspace",
    icon: "T",
    format: format.toLowerCase(),
    type: "bundled" as const,
    url: teamFeedUrl(url, format),
    // Archiving the team's last deck in a format must clear it from every list.
    mayBeEmpty: true,
  }));
}

export const FEED_REGISTRY: FeedSource[] = [
  ...teamDecksSource(),
  {
    id: "starter-decks",
    name: "Starter Decks",
    description: "Beginner-friendly mono and two-color decks",
    icon: "S",
    type: "bundled",
    url: "/feeds/starter-decks.json",
  },
  {
    id: "mtggoldfish-standard",
    name: "Standard Meta",
    description: "Top Standard metagame decks",
    icon: "M",
    format: "standard",
    type: "bundled",
    url: "/feeds/mtggoldfish-standard.json",
  },
  {
    id: "mtggoldfish-modern",
    name: "Modern Meta",
    description: "Top Modern metagame decks",
    icon: "M",
    format: "modern",
    type: "bundled",
    url: "/feeds/mtggoldfish-modern.json",
  },
  {
    id: "mtggoldfish-pioneer",
    name: "Pioneer Meta",
    description: "Top Pioneer metagame decks",
    icon: "M",
    format: "pioneer",
    type: "bundled",
    url: "/feeds/mtggoldfish-pioneer.json",
  },
  {
    id: "mtggoldfish-commander",
    name: "Commander Meta",
    description: "Top Commander metagame decks",
    icon: "M",
    format: "commander",
    type: "bundled",
    url: "/feeds/mtggoldfish-commander.json",
  },
  {
    id: "topdeck-cedh",
    name: "cEDH Meta",
    description: "Top finishes from recent cEDH tournaments",
    icon: "T",
    format: "commander",
    type: "bundled",
    url: "/feeds/topdeck-cedh.json",
    // TopDeck.gg Developer Terms §6.1: a visible credit linking to TopDeck.gg.
    attribution: { name: "TopDeck.gg", url: "https://topdeck.gg" },
  },
  {
    id: "mtggoldfish-legacy",
    name: "Legacy Meta",
    description: "Top Legacy metagame decks",
    icon: "M",
    format: "legacy",
    type: "bundled",
    url: "/feeds/mtggoldfish-legacy.json",
  },
  {
    id: "mtggoldfish-vintage",
    name: "Vintage Meta",
    description: "Top Vintage metagame decks",
    icon: "M",
    format: "vintage",
    type: "bundled",
    url: "/feeds/mtggoldfish-vintage.json",
  },
  {
    id: "mtggoldfish-pauper",
    name: "Pauper Meta",
    description: "Top Pauper metagame decks",
    icon: "M",
    format: "pauper",
    type: "bundled",
    url: "/feeds/mtggoldfish-pauper.json",
  },
];
