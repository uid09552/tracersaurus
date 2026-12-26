import { describe, expect, it } from 'vitest';
import { pickId, selectedStages, stageCell, stagesParam } from './dashboard.logic';

describe('stageCell (REQ-DSH-001, REQ-DSH-003)', () => {
  it('shows planned and actual dates of one stage, each with its label', () => {
    expect(
      stageCell({
        stageName: 'qa',
        plannedDate: '2026-12-20',
        actualAt: '2026-12-22T10:00:00Z',
      }),
    ).toEqual({ kind: 'actual', lines: ['planned 20-12-2026', 'actual 22-12-2026'] });
  });

  it('is a planned bar when there is only a planned date', () => {
    expect(stageCell({ stageName: 'prod', plannedDate: '2026-12-28' })).toEqual({
      kind: 'planned',
      lines: ['planned 28-12-2026'],
    });
  });

  it('shows the UTC date of an actual timestamp', () => {
    expect(stageCell({ stageName: 'dev', actualAt: '2026-12-02T23:30:00-05:00' }).lines).toEqual([
      'actual 03-12-2026',
    ]);
  });

  it('is empty without dates', () => {
    expect(stageCell({ stageName: 'dev' })).toEqual({ kind: 'none', lines: [] });
  });
});

describe('selectedStages (REQ-DSH-002)', () => {
  const available = ['dev', 'qa', 'prod'];

  it('selects every stage when the URL has no stages', () => {
    expect(selectedStages(null, available)).toEqual(available);
  });

  it('keeps the stage order of the project, not of the URL', () => {
    expect(selectedStages('prod,dev', available)).toEqual(['dev', 'prod']);
  });

  it('ignores unknown names and falls back to every stage when none is known', () => {
    expect(selectedStages('nope', available)).toEqual(available);
    expect(selectedStages('qa,nope', available)).toEqual(['qa']);
  });
});

describe('stagesParam (REQ-DSH-002)', () => {
  const available = ['dev', 'qa', 'prod'];

  it('leaves the URL alone while every stage is selected', () => {
    expect(stagesParam(available, available)).toBeUndefined();
  });

  it('lists the selected stages', () => {
    expect(stagesParam(['prod'], available)).toBe('prod');
  });
});

describe('pickId', () => {
  const items = [{ id: 'a' }, { id: 'b' }];

  it('keeps the requested id, even when the list does not show it (the API decides, REQ-DSH-008)', () => {
    expect(pickId(items, 'b')).toBe('b');
    expect(pickId(items, 'other-tenant')).toBe('other-tenant');
  });

  it('falls back to the first item when nothing is requested', () => {
    expect(pickId(items, undefined)).toBe('a');
  });

  it('is undefined when nothing is requested and the list is empty', () => {
    expect(pickId([], undefined)).toBeUndefined();
  });
});

describe('a rolled back stage (REQ-SCH-015)', () => {
  it('keeps its bar and date and says it was rolled back', () => {
    expect(
      stageCell({
        stageName: 'prod',
        actualAt: '2027-01-16T09:30:00Z',
        rolledBackAt: '2027-01-17T11:00:00Z',
      }),
    ).toEqual({ kind: 'actual', lines: ['actual 16-01-2027', 'rolled back 17-01-2027'] });
  });
});
