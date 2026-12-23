import { dayRange } from './audit-log.logic';

describe('audit log dates (REQ-AUD-003)', () => {
  it('includes both chosen days', () => {
    expect(dayRange('2027-01-01', '2027-01-31')).toEqual({
      from: '2027-01-01T00:00:00Z',
      to: '2027-02-01T00:00:00.000Z',
    });
    expect(dayRange('', 'x')).toEqual({});
  });
});
