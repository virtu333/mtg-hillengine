import { describe, expect, it } from 'vitest';
import { phaseDeckName, phaseSetupUrl, playableInPhase } from '../shared/phase.ts';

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

  it('only offers decks the feed carries', () => {
    expect(playableInPhase({ format: 'standard' }, true)).toBe(true);
    expect(playableInPhase({ format: 'standard', archived: true }, true)).toBe(false);
    expect(playableInPhase({ format: 'modern' }, true)).toBe(false);
    expect(playableInPhase({ format: 'standard' }, false)).toBe(false);
  });
});
