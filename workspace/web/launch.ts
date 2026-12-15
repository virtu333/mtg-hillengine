/**
 * Send the player to the game. The tab opened before the request is used when the browser
 * allowed it; when it blocked the pop-up, this tab goes instead, so the seat the workspace just
 * took for the player isn't left with nobody coming.
 */
export function goToGame(tab: Pick<Window, 'location' | 'close'> | null, url: string | null, here: Pick<Location, 'assign'>): 'tab' | 'here' | 'none' {
  if (!url) {
    tab?.close();
    return 'none';
  }
  if (tab && !(tab as Window).closed) {
    tab.location.href = url;
    return 'tab';
  }
  here.assign(url);
  return 'here';
}
