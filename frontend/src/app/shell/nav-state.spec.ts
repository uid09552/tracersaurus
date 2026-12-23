import { NAV_OPEN_KEY, readNavOpen, storeNavOpen } from './nav-state';

describe('side navigation state (REQ-NAV-003)', () => {
  beforeEach(() => localStorage.removeItem(NAV_OPEN_KEY));

  it('is closed until the reader opens it, and remembers the choice', () => {
    expect(readNavOpen()).toBe(false);
    storeNavOpen(true);
    expect(readNavOpen()).toBe(true);
    storeNavOpen(false);
    expect(readNavOpen()).toBe(false);
  });
});
