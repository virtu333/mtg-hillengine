import { teamWorkspaceUrl } from "../../stores/teamIdentity.ts";

/**
 * Team builds: the opponent closed the tab or lost connection. The team's
 * server keeps the seat for a while (a day by default), so this says the game waits rather than
 * counting down to a forfeit, and lets the player who stayed leave too: both
 * can pick the game up again from the workspace's Play page.
 */
/** "a day", "3 hours", "2 minutes": how long the server keeps the seat. */
export function waitWording(seconds: number | null): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds <= 0) return "a while";
  if (seconds >= 20 * 3600 && seconds <= 28 * 3600) return "a day";
  if (seconds >= 2 * 3600) return `${Math.round(seconds / 3600)} hours`;
  if (seconds >= 90 * 60) return "an hour or so";
  const minutes = Math.max(1, Math.round(seconds / 60));
  return minutes === 1 ? "a minute" : `${minutes} minutes`;
}

export function OpponentAway({ name, graceSeconds }: { name: string; graceSeconds: number | null }) {
  const workspace = teamWorkspaceUrl();
  return (
    <div className="tt tt-scrim" role="dialog" aria-label={`${name} left`}>
      <div className="tt-over">
        <div className="tt-over-head">
          <span className="tt-over-title">{name} left</span>
          <span className="tt-dig-sub">The game waits for them for {waitWording(graceSeconds)}. You can leave and come back to it too.</span>
        </div>
        {workspace && (
          <div className="tt-over-actions">
            <button type="button" className="tt-btn tt-quiet" onClick={() => window.location.assign(workspace)}>
              Leave for now
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
