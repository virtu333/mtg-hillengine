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
