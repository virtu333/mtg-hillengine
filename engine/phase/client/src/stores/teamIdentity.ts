/**
 * The signed-in team profile's name, when this client is served behind the
 * team workspace's sign-in. While set, it is the player's display name and
 * the name editors leave it alone, so finished matches are credited to the
 * right profile. No imports: the multiplayer store reads it.
 */
let profileName: string | null = null;

export function teamProfileName(): string | null {
  return profileName;
}

export function setTeamProfileName(name: string | null): void {
  profileName = name;
}

/**
 * The team workspace's address, from the profile, so the table can send a
 * player back there when they leave. `null` outside the team sign-in.
 */
let workspaceUrl: string | null = null;

export function teamWorkspaceUrl(): string | null {
  return workspaceUrl;
}

export function setTeamWorkspaceUrl(url: string | null): void {
  workspaceUrl = url && /^https?:\/\//.test(url) ? url.replace(/\/+$/, "") : null;
}
