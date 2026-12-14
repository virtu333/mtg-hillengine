/**
 * Writes the workspace's deck versions and frozen sideboard guides for the simulator.
 * Run: npm run sim:guides -- guides.json [http://localhost:8787] [format]
 * Then: hillsim run ... --guides guides.json. With a team password set on the server, export TEAM_PASSWORD first.
 */
import { writeFileSync } from 'node:fs';

const [file, base = process.env.WORKSPACE_URL ?? 'http://localhost:8787', format = 'standard'] = process.argv.slice(2);
if (!file) {
  console.error('usage: npm run sim:guides -- guides.json [workspace url] [format]');
  process.exit(1);
}
const headers: Record<string, string> = {};
if (process.env.TEAM_PASSWORD) headers.authorization = `Bearer ${process.env.TEAM_PASSWORD}`;
const res = await fetch(new URL(`/api/sim/guides?format=${encodeURIComponent(format)}`, base), { headers });
const body = await res.json().catch(() => ({}));
if (!res.ok) {
  console.error(`${res.status}: ${body.error ?? 'failed'}`);
  process.exit(1);
}
writeFileSync(file, JSON.stringify(body, null, 2));
const withGuide = body.decks.filter((d: { guide: unknown }) => d.guide).length;
console.log(`${body.decks.length} deck versions, ${withGuide} with a frozen guide, written to ${file}.`);
