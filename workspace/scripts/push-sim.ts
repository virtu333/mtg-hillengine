/**
 * Sends a simulator report (hillsim run ... --out report.json) to the workspace.
 * Run: npm run sim:push -- report.json [http://localhost:8787]
 * With a team password set on the server, export TEAM_PASSWORD first.
 */
import { readFileSync } from 'node:fs';

const [file, base = process.env.WORKSPACE_URL ?? 'http://localhost:8787'] = process.argv.slice(2);
if (!file) {
  console.error('usage: npm run sim:push -- report.json [workspace url]');
  process.exit(1);
}
const headers: Record<string, string> = { 'content-type': 'application/json' };
if (process.env.TEAM_PASSWORD) headers.authorization = `Bearer ${process.env.TEAM_PASSWORD}`;
const res = await fetch(new URL('/api/ingest/sim', base), { method: 'POST', headers, body: readFileSync(file, 'utf8') });
const body = await res.json().catch(() => ({}));
if (!res.ok) {
  console.error(`${res.status}: ${body.error ?? 'failed'}`);
  for (const p of body.problems ?? []) console.error(`  ${p}`);
  process.exit(1);
}
const studies = body.studies ?? [];
console.log(`${studies.length} studies sent, ${studies.filter((s: { created: boolean }) => s.created).length} new.`);
