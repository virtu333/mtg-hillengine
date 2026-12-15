import { teamWorkspaceUrl } from "../../stores/teamIdentity.ts";

/**
 * Team builds: the opponent closed the tab or lost connection. The team's
 * server keeps the seat for a day, so this says the game waits rather than
 * counting down to a forfeit, and lets the player who stayed leave too: both
 * can pick the game up again from the workspace's Play page.
 */
export function OpponentAway({ name }: { name: string }) {
  const workspace = teamWorkspaceUrl();
  return (
    <div className="tt tt-scrim" role="dialog" aria-label={`${name} left`}>
      <div className="tt-over">
        <div className="tt-over-head">
          <span className="tt-over-title">{name} left</span>
          <span className="tt-dig-sub">The game waits for them for a day. You can leave and come back to it too.</span>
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
