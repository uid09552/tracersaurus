import { menuFor, type MenuTarget } from './calendar-menu.logic';

const train = { id: 't1', name: 'RT 1', projectId: 'p1', archived: false };
const ids = (target: MenuTarget, write = true) => menuFor(target, write).map((i) => i.id);

describe('menuFor (REQ-SCH-013)', () => {
  it('offers to add things on a day; a milestone needs a release train on that day', () => {
    expect(ids({ kind: 'day', day: '2027-01-15', entries: 0, trains: [] })).toEqual([
      'new-release',
      'new-train',
    ]);
    expect(ids({ kind: 'day', day: '2027-01-15', entries: 2, trains: [train] })).toEqual([
      'open-day',
      'new-release',
      'new-train',
      'new-milestone',
    ]);
  });

  it('edits, extends and archives a release train', () => {
    expect(ids({ kind: 'train', train })).toEqual([
      'panel',
      'open-train',
      'edit-train',
      'new-release',
      'new-milestone',
      'archive-train',
    ]);
    expect(ids({ kind: 'train', train: { ...train, archived: true } })).toEqual([
      'panel',
      'open-train',
      'restore-train',
    ]);
  });

  it('changes, moves and withdraws a release, by its state and its trains', () => {
    const entry = { state: 'planned', version: '2.4.0', serviceName: 'payments' };
    expect(ids({ kind: 'entry', entry, trains: [train] })).toEqual([
      'open-version',
      'mark-released',
      'edit-event',
      'add-to-train',
      'remove-from:t1',
      'withdraw',
    ]);
    expect(ids({ kind: 'entry', entry: { ...entry, state: 'released' }, trains: [] })).toEqual([
      'open-version',
      'edit-event',
      'add-to-train',
      'withdraw',
    ]);
  });

  it('edits and deletes a milestone; a reached one cannot be reached again', () => {
    expect(ids({ kind: 'milestone', milestone: { state: 'open' } })).toEqual([
      'open-train',
      'reach-milestone',
      'edit-milestone',
      'delete-milestone',
    ]);
    expect(ids({ kind: 'milestone', milestone: { state: 'reached' } })).not.toContain(
      'reach-milestone',
    );
  });

  it('gives a viewer only what opens something', () => {
    const entry = { state: 'planned', version: '1', serviceName: 's' };
    expect(ids({ kind: 'day', day: '2027-01-15', entries: 0, trains: [train] }, false)).toEqual([]);
    expect(ids({ kind: 'day', day: '2027-01-15', entries: 1, trains: [] }, false)).toEqual([
      'open-day',
    ]);
    expect(ids({ kind: 'train', train }, false)).toEqual(['panel', 'open-train']);
    expect(ids({ kind: 'entry', entry, trains: [train] }, false)).toEqual(['open-version']);
    expect(ids({ kind: 'milestone', milestone: { state: 'open' } }, false)).toEqual(['open-train']);
  });
});
