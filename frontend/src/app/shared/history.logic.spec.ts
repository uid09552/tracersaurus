import { describeChanges, KINDS } from './history.logic';

describe('change history text (REQ-AUD-002)', () => {
  const change = (operation: string, changes: { field: string; from: unknown; to: unknown }[]) =>
    describeChanges({ operation, changes });

  it('shows old and new values', () => {
    expect(change('update', [{ field: 'plannedDate', from: '2027-02-01', to: '2027-03-15' }])).toBe(
      'plannedDate: 2027-02-01 → 2027-03-15',
    );
    expect(change('update', [{ field: 'reason', from: null, to: 'moved' }])).toBe(
      'reason: – → moved',
    );
  });

  it('shows only the values of a new or removed record', () => {
    expect(change('create', [{ field: 'name', from: null, to: 'shop' }])).toBe('name: shop');
    expect(change('delete', [{ field: 'tags', from: { a: 'b' }, to: null }])).toBe(
      'tags: {"a":"b"}',
    );
  });

  it('shortens long values', () => {
    const text = change('create', [{ field: 'releaseNotes', from: null, to: 'x'.repeat(500) }]);
    expect(text.length).toBeLessThan(140);
    expect(text.endsWith('…')).toBe(true);
  });

  it('names every kind of record', () => {
    expect(Object.keys(KINDS)).toHaveLength(12);
  });
});
