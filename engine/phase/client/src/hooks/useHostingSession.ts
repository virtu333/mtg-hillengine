import { useEffect, useState } from "react";
import { useLocation, useNavigate } from "react-router";

import { isTeamMode, START_PATH } from "../config/teamMode";
import { loadWsSession } from "../services/multiplayerSession";
import { useEffectiveOffline } from "../stores/connectivityStore";
import { useMultiplayerStore } from "../stores/multiplayerStore";

/**
 * Team build: whether this page is the waiting room the browser's saved seat belongs to.
 * The workspace opens every Play in a new tab and the browser keeps one saved seat for all
 * of them, so a page that is not that room (a bot game, a game being played, a deck page)
 * must not take the room's connection: the waiting tab would go on saying "Waiting for a
 * teammate" while the match opens somewhere else, or nowhere.
 */
export function isSavedWaitingRoom(pathname: string, search: string): boolean {
  if (pathname !== START_PATH) return false;
  const params = new URLSearchParams(search);
  if (params.has("join") || params.has("resume")) return false;
  const vs = params.get("vs");
  if (vs === "bot" || vs === "goldfish") return false;
  // A lobby game's page names its code; the start page without one hosts whatever is saved.
  const code = params.get("code");
  return !code || loadWsSession()?.gameCode?.toUpperCase() === code.toUpperCase();
}

/**
 * Watches for a pending game route set by the hosting WebSocket's GameStarted
 * handler and navigates to it. This is the only place React Router interacts
 * with the hosting lifecycle — the store itself stays router-free.
 */
export function useHostingSession(): void {
  const effectiveOffline = useEffectiveOffline();
  const pendingGameRoute = useMultiplayerStore((s) => s.pendingGameRoute);
  const clearPendingGameRoute = useMultiplayerStore((s) => s.clearPendingGameRoute);
  const resumeServerHosting = useMultiplayerStore((s) => s.resumeServerHosting);
  const navigate = useNavigate();
  const { pathname, search } = useLocation();
  // Decided in an effect, not while rendering: reading the saved session drops
  // one that has expired, which is a store update.
  const [mayResume, setMayResume] = useState(false);
  useEffect(() => {
    setMayResume(!isTeamMode() || isSavedWaitingRoom(pathname, search));
  }, [pathname, search]);

  useEffect(() => {
    if (effectiveOffline || !mayResume) return;
    resumeServerHosting();
  }, [effectiveOffline, mayResume, resumeServerHosting]);

  useEffect(() => {
    if (pendingGameRoute) {
      navigate(pendingGameRoute);
      clearPendingGameRoute();
    }
  }, [pendingGameRoute, navigate, clearPendingGameRoute]);
}
