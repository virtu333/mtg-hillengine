import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { createApp } from '../server/app.ts';
import { seedDecks } from '../server/seed.ts';
import { Store } from '../server/store.ts';
import { CardIndex } from '../shared/cards.ts';
import { cards, izzet } from './fixtures.ts';

function manifest() {
  const dir = mkdtempSync(path.join(tmpdir(), 'seed-'));
  writeFileSync(path.join(dir, 'izzet.txt'), `# comment\n${izzet.replace('\n\n', '\n\nsideboard\n')}\n`);
  writeFileSync(path.join(dir, 'other.txt'), izzet.replace('4 Opt', '4 Negate'));
  const file = path.join(dir, 'm.json');
  writeFileSync(file, JSON.stringify({ id: 'test-seed', source: 'test', decks: [
    { name: 'Izzet Tempo', kind: 'ours', fieldShare: 0.05, file: 'izzet.txt' },
    { name: 'Golgari', kind: 'gauntlet', fieldShare: 0.1, file: 'other.txt' },
  ] }));
  return file;
}

describe('starting decks', () => {
  it('adds missing decks once and leaves later edits alone', async () => {
    const store = new Store(':memory:');
    const file = manifest();
    const first = seedDecks(store, cards, file)!;
    expect(first.added).toEqual(['Izzet Tempo', 'Golgari']);
    const app = createApp({ store, cards });
    const decks = await (await app.request('/api/decks')).json();
    const izz = decks.find((d: any) => d.name === 'Izzet Tempo');
    expect(izz.kind).toBe('ours');
    expect(izz.latest).toMatchObject({ number: 1, mainCount: 60, sideCount: 15, errors: 0 });
    expect(decks.find((d: any) => d.name === 'Golgari')).toMatchObject({ kind: 'gauntlet', fieldShare: 0.1 });

    // Rename one and delete the other: a restart must not bring either back.
    await app.request(`/api/decks/${izz.id}`, { method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ name: 'Izzet v2' }) });
    store.delete('decks', decks.find((d: any) => d.name === 'Golgari').id);
    const again = seedDecks(store, cards, file)!;
    expect(again).toMatchObject({ added: [], listed: [], skipped: [], moved: [] });
    expect(store.all<any>('decks').map((d) => d.name)).toEqual(['Izzet v2']);
  });

  it('fills a list-less deck registered by match logging, and keeps a deck that already has a list', () => {
    const store = new Store(':memory:');
    store.put('decks', { id: 'g', name: 'golgari', format: 'standard', kind: 'ours', createdAt: '' });
    store.put('decks', { id: 'i', name: 'Izzet Tempo', format: 'standard', kind: 'ours', createdAt: '' });
    store.put('versions', { id: 'v', deckId: 'i', number: 1, hash: 'x', main: [], side: [], notes: '', source: 'edit', createdAt: '' });
    const r = seedDecks(store, cards, manifest())!;
    expect(r).toMatchObject({ added: [], listed: ['Golgari'], skipped: ['Izzet Tempo'] });
    expect(store.get<any>('decks', 'g')).toMatchObject({ name: 'golgari', kind: 'ours', fieldShare: 0.1 });
    expect(store.all<any>('versions').filter((v) => v.deckId === 'g')).toHaveLength(1);
    expect(store.all<any>('versions').filter((v) => v.deckId === 'i')).toHaveLength(1);
  });

  it('waits for card data', () => {
    const store = new Store(':memory:');
    expect(seedDecks(store, new CardIndex({ updatedAt: '', cards: [] }), manifest())).toBeUndefined();
    expect(store.all('decks')).toEqual([]);
    expect(seedDecks(store, cards, manifest())!.added).toHaveLength(2);
  });

  it('moves a seeded deck to ours once, and leaves a later choice alone', () => {
    const store = new Store(':memory:');
    const file = manifest();
    seedDecks(store, cards, file);
    const m = JSON.parse(readFileSync(file, 'utf8'));
    m.kindChanges = [{ id: 'golgari-ours', name: 'golgari', kind: 'ours' }];
    writeFileSync(file, JSON.stringify(m));
    expect(seedDecks(store, cards, file)!.moved).toEqual(['golgari']);
    const g = store.all<any>('decks').find((d) => d.name === 'Golgari');
    expect(g.kind).toBe('ours');
    store.put('decks', { ...g, kind: 'gauntlet' });
    expect(seedDecks(store, cards, file)!.moved).toEqual([]);
    expect(store.get<any>('decks', g.id).kind).toBe('gauntlet');
  });
});
