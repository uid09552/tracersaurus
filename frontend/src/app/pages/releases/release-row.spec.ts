import type { ReleaseSummary } from '../../api/generated/types.gen';
import { rowOf } from './release-row';

const TODAY = '2027-01-04';

/** REQ-REL-006: a row says who puts the release at risk, and why. */
describe('rowOf', () => {
  const summary = {
    serviceVersionId: 'c',
    serviceName: 'checkout',
    projectId: 'p',
    projectName: 'shop',
    version: '3.4.0',
    tags: {},
    stages: [],
    status: 'open',
    atRisk: true,
    upstreamCount: 1,
    downstreamCount: 0,
    linksTruncated: false,
    firstRisk: {
      serviceVersion: { serviceName: 'auth', version: '2.8.0' },
      state: 'atRisk',
      stageName: 'prod',
      plannedDate: '2027-01-11',
    },
  } as unknown as ReleaseSummary;

  it('names the first release at risk with its reason', () => {
    expect(rowOf(summary, TODAY).risk).toBe('auth 2.8.0: prod planned 11-01-2027, too late');
  });

  it('links to the service and the version (REQ-REL-006)', () => {
    const row = rowOf({ ...summary, serviceId: 's' }, TODAY);
    expect([row.serviceHref, row.href]).toEqual([
      '/projects/p/services/s',
      '/projects/p/versions/c',
    ]);
  });

  it('says nothing without a risk', () => {
    expect(rowOf({ ...summary, firstRisk: undefined }, TODAY).risk).toBe('');
  });
});
