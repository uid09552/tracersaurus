import { describe, expect, it } from 'vitest';
import {
  ariaSort,
  checkRange,
  defaultRange,
  nextSort,
  queryFor,
  readQuery,
  type Filters,
} from './schedule.logic';

const NOW = new Date('2027-03-10T15:00:00Z');
const params = (text: string) => new URLSearchParams(text);

describe('defaultRange', () => {
  it('runs from 30 days back to 60 days ahead, in UTC days', () => {
    expect(defaultRange(NOW)).toEqual({ from: '2027-02-08', to: '2027-05-09' });
  });
});

describe('readQuery', () => {
  it('uses the defaults for an empty query', () => {
    expect(readQuery(params(''), NOW)).toEqual({
      from: '2027-02-08',
      to: '2027-05-09',
      q: '',
      state: '',
      late: '',
      includeArchived: false,
      sort: 'date',
    });
  });

  it('reads every filter and ignores values the API would refuse', () => {
    const f = readQuery(
      params(
        'from=2027-01-01&to=2027-01-31&q=pay&state=planned&late=true&includeArchived=true&sort=-serviceName',
      ),
      NOW,
    );
    expect(f).toEqual({
      from: '2027-01-01',
      to: '2027-01-31',
      q: 'pay',
      state: 'planned',
      late: 'true',
      includeArchived: true,
      sort: '-serviceName',
    });
    const bad = readQuery(params('from=yesterday&state=done&late=maybe&sort=colour'), NOW);
    expect(bad.from).toBe('2027-02-08');
    expect(bad.state).toBe('');
    expect(bad.late).toBe('');
    expect(bad.sort).toBe('date');
  });
});

describe('a range date that does not exist (#262)', () => {
  it('is refused before it reaches the API', () => {
    expect(checkRange('2027-02-30', '2027-03-02')).toBe('Pick both dates.');
  });
});

describe('queryFor', () => {
  it('leaves out what is the default, so the URL stays short', () => {
    const defaults = readQuery(params(''), NOW);
    expect(queryFor(defaults, NOW)).toEqual({
      from: null,
      to: null,
      q: null,
      state: null,
      late: null,
      includeArchived: null,
      sort: null,
    });
    const changed: Filters = {
      ...defaults,
      q: 'pay',
      state: 'released',
      sort: '-date',
      includeArchived: true,
    };
    expect(queryFor(changed, NOW)).toMatchObject({
      q: 'pay',
      state: 'released',
      sort: '-date',
      includeArchived: 'true',
    });
  });
});

describe('sorting', () => {
  it('flips the same column and starts a new one ascending', () => {
    expect(nextSort('date', 'date')).toBe('-date');
    expect(nextSort('-date', 'date')).toBe('date');
    expect(nextSort('date', 'version')).toBe('version');
    expect(ariaSort('-stage', 'stage')).toBe('descending');
    expect(ariaSort('stage', 'stage')).toBe('ascending');
    expect(ariaSort('stage', 'version')).toBe('none');
  });
});

describe('checkRange', () => {
  it('accepts up to 400 days, inclusive, and refuses an upside-down range', () => {
    expect(checkRange('2027-01-01', '2027-01-31')).toBeNull();
    expect(checkRange('2027-01-01', '2028-02-04')).toBeNull();
    expect(checkRange('2027-01-01', '2028-02-05')).toBe('The range is at most 400 days.');
    expect(checkRange('2027-02-01', '2027-01-01')).toBe('The end date is before the start date.');
    expect(checkRange('', '2027-01-01')).toBe('Pick both dates.');
  });
});
