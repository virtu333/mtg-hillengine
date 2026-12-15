import { describe, expect, it, vi } from 'vitest';
import { goToGame } from '../web/launch.ts';

describe('going to the game from Play', () => {
  it('uses the tab opened for it', () => {
    const tab = { location: { href: '' }, close: vi.fn(), closed: false } as any;
    const here = { assign: vi.fn() };
    expect(goToGame(tab, 'https://game.test/start', here)).toBe('tab');
    expect(tab.location.href).toBe('https://game.test/start');
    expect(here.assign).not.toHaveBeenCalled();
  });

  it('goes in this tab when the browser blocked the new one', () => {
    const here = { assign: vi.fn() };
    expect(goToGame(null, 'https://game.test/start', here)).toBe('here');
    expect(here.assign).toHaveBeenCalledWith('https://game.test/start');
    const closed = { location: { href: '' }, close: vi.fn(), closed: true } as any;
    expect(goToGame(closed, 'https://game.test/start', here)).toBe('here');
  });

  it('closes the opened tab when there is no game to go to', () => {
    const tab = { location: { href: '' }, close: vi.fn(), closed: false } as any;
    expect(goToGame(tab, null, { assign: vi.fn() })).toBe('none');
    expect(tab.close).toHaveBeenCalled();
  });
});
