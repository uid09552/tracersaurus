import { describe, expect, it } from 'vitest';
import { apiQuery, filtersQuery, readFilters, totalOf } from './releases-tab.logic';

const NOW = new Date('2027-01-04T10:00:00Z');
const UUID = '00000000-0000-4000-8000-000000000001';
const read = (query: string) => readFilters(new URLSearchParams(query), NOW);

/** REQ-REL-006: filters are in the URL. */
describe('release filters', () => {
  it('start 30 days back and 30 days ahead', () => {
    expect(read('')).toEqual({
      from: '2026-12-05',
      to: '2027-02-03',
      project: '',
      stage: '',
      status: '',
      q: '',
      order: 'date',
    });
  });

  it('read the URL and ignore what the API would refuse', () => {
    const f = read(
      `from=2027-01-01&to=nope&project=${UUID}&stage=x&status=overdue&q=pay&order=-serviceName`,
    );
    expect(f).toMatchObject({
      from: '2027-01-01',
      to: '2027-02-03',
      project: UUID,
      stage: '',
      status: 'overdue',
      q: 'pay',
      order: '-serviceName',
    });
    expect(read('status=late&order=stage')).toMatchObject({ status: '', order: 'date' });
  });

  it('write only what differs from the default', () => {
    expect(filtersQuery(read(''), NOW)).toEqual({
      from: null,
      to: null,
      project: null,
      stage: null,
      status: null,
      q: null,
      order: null,
    });
    expect(filtersQuery(read('status=open&from=2027-01-01'), NOW)).toMatchObject({
      status: 'open',
      from: '2027-01-01',
    });
  });

  it('become the API query; a single letter is not sent', () => {
    expect(apiQuery(read(`project=${UUID}&stage=${UUID}&status=open&q=a`))).toEqual({
      from: '2026-12-05',
      to: '2027-02-03',
      projectId: UUID,
      stageId: UUID,
      status: 'open',
      q: undefined,
      sort: 'date',
      cursor: undefined,
    });
    expect(apiQuery(read('q=ab'), 'c1')).toMatchObject({ q: 'ab', cursor: 'c1' });
  });

  it('counts the matches of a status, or all of them', () => {
    const counts = { open: 3, overdue: 2, dueSoon: 1, released: 1 };
    expect(totalOf(counts, '')).toBe(6);
    expect(totalOf(counts, 'overdue')).toBe(2);
  });
});
