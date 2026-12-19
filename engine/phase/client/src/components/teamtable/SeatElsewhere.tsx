import { teamWorkspaceUrl } from "../../stores/teamIdentity.ts";
import "./teamTable.css";

/**
 * Team builds: this tab's seat was taken by another tab of the same browser
 * (see seatTabs.ts). The table is gone from this tab; loading the page again
 * takes the seat back, and the other tab then shows this notice.
 */
export function SeatElsewhere() {
  const workspace = teamWorkspaceUrl();
  return (
    <main className="tt">
      <div className="tt-scrim" role="dialog" aria-label="This game was opened in another tab">
        <div className="tt-over">
          <div className="tt-over-head">
            <span className="tt-over-title">This game was opened in another tab</span>
            <span className="tt-dig-sub">Your seat moved to that tab.</span>
          </div>
          <div className="tt-over-actions">
            <button type="button" className="tt-btn tt-go" onClick={() => window.location.reload()}>
              Play in this tab
            </button>
            {workspace && (
              <button type="button" className="tt-btn tt-quiet" onClick={() => window.location.assign(workspace)}>
                Back to the workspace
              </button>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}
