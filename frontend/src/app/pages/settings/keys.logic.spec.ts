import { mcpConfig } from './keys.logic';
import {
  addDays,
  checkKey,
  defaultExpiry,
  expiryTimestamp,
  latestExpiry,
  rolesFor,
  stateOf,
} from './keys.logic';

const NOW = new Date('2027-01-15T08:00:00Z');

describe('API key form logic', () => {
  it('offers 90 days and accepts up to 365 days', () => {
    expect(defaultExpiry(NOW)).toBe('2027-04-15');
    expect(addDays(NOW, 1)).toBe('2027-01-16');
    expect(latestExpiry(NOW)).toBe('2028-01-14');
  });

  it('lets a viewer create only viewer keys', () => {
    expect(rolesFor('user')).toEqual(['user', 'viewer']);
    expect(rolesFor('viewer')).toEqual(['viewer']);
  });

  it('ends the chosen day at the last second, in UTC', () => {
    expect(expiryTimestamp('2027-04-15')).toBe('2027-04-15T23:59:59Z');
  });

  it('accepts a valid form', () => {
    expect(checkKey({ name: 'ci', expiry: '2027-04-15' }, NOW)).toEqual({});
    expect(checkKey({ name: 'ci', expiry: latestExpiry(NOW) }, NOW)).toEqual({});
  });

  it('names the field that is wrong', () => {
    expect(Object.keys(checkKey({ name: '', expiry: '2027-04-15' }, NOW))).toEqual(['name']);
    expect(Object.keys(checkKey({ name: ' ci', expiry: '2027-04-15' }, NOW))).toEqual(['name']);
    expect(Object.keys(checkKey({ name: 'x'.repeat(121), expiry: '2027-04-15' }, NOW))).toEqual([
      'name',
    ]);
    expect(checkKey({ name: 'ci', expiry: '' }, NOW)['expiry']).toContain('Choose');
    expect(checkKey({ name: 'ci', expiry: '2027-01-15' }, NOW)['expiry']).toContain('future');
    expect(checkKey({ name: 'ci', expiry: '2028-01-15' }, NOW)['expiry']).toContain('365');
  });

  it('tells active, expired and revoked keys apart', () => {
    expect(stateOf({ expiresAt: '2027-04-15T23:59:59Z' }, NOW)).toBe('active');
    expect(stateOf({ expiresAt: '2027-01-10T23:59:59Z' }, NOW)).toBe('expired');
    expect(
      stateOf({ expiresAt: '2027-04-15T23:59:59Z', revokedAt: '2027-01-01T00:00:00Z' }, NOW),
    ).toBe('revoked');
  });
});

describe('MCP configuration (REQ-KEY-009)', () => {
  const headers = (json: string) => JSON.parse(json).mcpServers.tracersaurus.headers;

  it('holds the key if there is one, else the placeholder', () => {
    expect(headers(mcpConfig('https://t.example'))).toEqual({
      'X-API-Key': '${TRACERSAURUS_KEY}',
    });
    expect(headers(mcpConfig('https://t.example', 'trsk_a_b'))).toEqual({
      'X-API-Key': 'trsk_a_b',
    });
  });
});
