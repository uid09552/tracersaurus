import { scrollLeftFor } from './focus-today';

describe('scrollLeftFor (REQ-DSH-046)', () => {
  it('centers today in the part that the sticky columns leave free', () => {
    expect(scrollLeftFor(1000, 800, 200)).toBe(500);
  });

  it('does not scroll before the start', () => {
    expect(scrollLeftFor(300, 800, 200)).toBe(0);
  });
});
