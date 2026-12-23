import { arrange, remember } from './board';

const DEFAULTS = [
  { id: 'a', title: 'A', columnSpan: 2, rowSpan: 3 },
  { id: 'b', title: 'B', columnSpan: 2, rowSpan: 3 },
  { id: 'c', title: 'C', columnSpan: 4, rowSpan: 3 },
];

describe('the layout of a board (REQ-NAV-004)', () => {
  it('is the default one when nothing usable was stored', () => {
    for (const stored of [null, 7, 'x', [null, 3]]) {
      expect(arrange(DEFAULTS, stored)).toEqual(DEFAULTS);
    }
  });

  it('keeps the stored order, size and column, with the current titles', () => {
    const stored = [
      { id: 'c', columnSpan: 2, rowSpan: 5, columnOffset: { 4: 2 } },
      { id: 'gone', columnSpan: 1, rowSpan: 1 },
      { id: 'a', columnSpan: 2, rowSpan: 3 },
    ];
    const layout = arrange(DEFAULTS, stored);
    expect(layout.map((e) => e.id)).toEqual(['c', 'b', 'a']);
    expect(layout[0]).toEqual({
      id: 'c',
      title: 'C',
      columnSpan: 2,
      rowSpan: 5,
      columnOffset: { 4: 2 },
    });
  });

  it('remembers the place of a panel that is not shown right now', () => {
    const before = remember(null, [DEFAULTS[2], DEFAULTS[1], DEFAULTS[0]]);
    const after = remember(before, [DEFAULTS[0], DEFAULTS[2]]);
    expect(after.map((e) => e.id)).toEqual(['a', 'b', 'c']);
    expect(after).toHaveLength(3);
  });
});
