import { describe, expect, it } from 'vitest';
import { switchTab, tabOf } from './releases-page.logic';

const params = (query: string) => new URLSearchParams(query);

/** REQ-REL-005: the tab is in the URL; addresses from before the tabs show the old table. */
describe('tabOf', () => {
  it.each([
    ['', 'releases'],
    ['tab=releases', 'releases'],
    ['tab=graph', 'graph'],
    ['tab=dates', 'dates'],
    ['from=2027-01-01', 'dates'],
    ['to=2027-01-31', 'dates'],
    ['q=pay', 'dates'],
    ['state=planned', 'dates'],
    ['late=true', 'dates'],
    ['includeArchived=true', 'dates'],
    ['sort=-date', 'dates'],
    ['project=p1', 'releases'],
    ['release=r1', 'releases'],
    ['status=overdue', 'releases'],
    ['tab=releases&from=2027-01-01', 'releases'],
    ['tab=nonsense', 'releases'],
    ['tab=nonsense&late=true', 'dates'],
  ])('"%s" opens %s', (query, tab) => {
    expect(tabOf(params(query))).toBe(tab);
  });
});

describe('switchTab', () => {
  const releases = {
    tab: 'releases',
    from: '2027-01-01',
    q: 'check',
    status: 'open',
    release: 'r1',
    project: 'p1',
  };

  it('keeps everything between Releases and the graph', () => {
    expect(switchTab(releases, 'graph', {}).params).toEqual({ ...releases, tab: 'graph' });
  });

  it('drops the parameters of the tab it leaves, except release and the shared project', () => {
    expect(switchTab(releases, 'dates', {}).params).toEqual({
      tab: 'dates',
      release: 'r1',
      project: 'p1',
    });
  });

  it('brings the filters back on return, with the release and project of now', () => {
    const left = switchTab(releases, 'dates', {});
    const dates = { ...left.params, late: 'true' };
    const back = switchTab(dates, 'releases', left.kept);
    expect(back.params).toEqual(releases);
    expect(switchTab(back.params, 'dates', back.kept).params).toEqual(dates);
  });
});
