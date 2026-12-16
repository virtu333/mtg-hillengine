import { describe, expect, it } from 'vitest';
import { phaseDeckName, phaseSetupUrl, phaseStartUrl, playableInPhase } from '../shared/phase.ts';

describe('Play link into the game client', () => {
  it('names decks the way the team-decks feed does', () => {
    expect(phaseDeckName({ name: 'Dimir Midrange', kind: 'ours' })).toBe('Dimir Midrange (team)');
    expect(phaseDeckName({ name: 'Mono-Red Aggro', kind: 'gauntlet' })).toBe('Mono-Red Aggro (gauntlet)');
  });

  it('opens match setup with the deck picked', () => {
    const url = new URL(phaseSetupUrl('https://game.test/', { name: 'Azorius Control & Co', kind: 'ours' }));
    expect(url.origin + url.pathname).toBe('https://game.test/setup');
    expect(url.searchParams.get('deck')).toBe('Azorius Control & Co (team)');
  });

  it('starts a game with the deck, opponent and best-of picked in the workspace', () => {
    const url = new URL(phaseStartUrl('https://game.test/', { name: 'Dimir Control', kind: 'ours' }, { format: 'standard', versionId: 'v1', opponent: 'bot', match: 'bo1' }));
    expect(url.origin + url.pathname).toBe('https://game.test/start');
    expect(Object.fromEntries(url.searchParams)).toEqual({ deck: 'Dimir Control (team)', format: 'Standard', version: 'v1', vs: 'bot', match: 'bo1' });
  });

  it('asks for the typical-player bot only when picked', () => {
    const typical = new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'bot', match: 'bo3', style: 'typical' }));
    expect(typical.searchParams.get('style')).toBe('typical');
    const strongest = new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'bot', match: 'bo3', style: 'strongest' }));
    expect(strongest.searchParams.get('style')).toBeNull();
    const mate = new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'teammate', match: 'bo3', style: 'typical' }));
    expect(mate.searchParams.get('style')).toBeNull();
  });

  it('passes the bot hand-reading strength only for bot games', () => {
    const bot = new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'bot', match: 'bo3', read: 'full' }));
    expect(bot.searchParams.get('read')).toBe('full');
    const mate = new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'teammate', match: 'bo3', read: 'full' }));
    expect(mate.searchParams.get('read')).toBeNull();
    const closed = new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'bot', match: 'bo3', read: 'standard', lists: 'closed' }));
    expect(closed.searchParams.get('lists')).toBe('closed');
    expect(bot.searchParams.get('lists')).toBeNull();
    // A teammate game's host picks the lists for both seats; the joiner's page gets them from the game.
    const host = { lobbyId: 'g1', code: 'ABC123' };
    expect(new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'teammate', match: 'bo3', lists: 'closed', host })).searchParams.get('lists')).toBe('closed');
    expect(new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'teammate', match: 'bo3', lists: 'open', host })).searchParams.get('lists')).toBeNull();
    expect(new URL(phaseStartUrl('https://game.test/', 'Dimir Control (team)', { format: 'standard', opponent: 'teammate', match: 'bo3', lists: 'closed', join: 'ABC123' })).searchParams.get('lists')).toBeNull();
  });

  it('only offers decks the feed carries', () => {
    expect(playableInPhase({ format: 'standard' }, true)).toBe(true);
    expect(playableInPhase({ format: 'standard', archived: true }, true)).toBe(false);
    expect(playableInPhase({ format: 'modern' }, true)).toBe(false);
    expect(playableInPhase({ format: 'standard' }, false)).toBe(false);
  });
});
