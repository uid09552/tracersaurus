import { checkTag, move, suggestKeys, tagKeysOf } from './settings.logic';

describe('move', () => {
  it('moves an item and leaves the input alone', () => {
    const input = ['a', 'b', 'c'];
    expect(move(input, 2, 0)).toEqual(['c', 'a', 'b']);
    expect(move(input, 0, 2)).toEqual(['b', 'c', 'a']);
    expect(input).toEqual(['a', 'b', 'c']);
  });
  it('ignores a move outside the list or to the same place', () => {
    expect(move(['a', 'b'], 0, 0)).toEqual(['a', 'b']);
    expect(move(['a', 'b'], 0, 5)).toEqual(['a', 'b']);
    expect(move(['a', 'b'], -1, 0)).toEqual(['a', 'b']);
  });
});

describe('tag keys', () => {
  const services: { tags: Record<string, string> }[] = [
    { tags: { team: 'x', tier: '1' } },
    { tags: { team: 'y', region: 'eu' } },
  ];
  it('collects each key once, sorted', () => {
    expect(tagKeysOf(services)).toEqual(['region', 'team', 'tier']);
  });
  it('suggests by prefix, without keys already used', () => {
    expect(suggestKeys(['region', 'team', 'tier'], 'T', [])).toEqual(['team', 'tier']);
    expect(suggestKeys(['region', 'team', 'tier'], 't', ['team'])).toEqual(['tier']);
    expect(suggestKeys(['team'], '', [])).toEqual([]);
    expect(suggestKeys(['team'], 'team', [])).toEqual([]);
  });
});

describe('checkTag', () => {
  it('accepts a valid pair', () => {
    expect(checkTag('team', 'checkout', {})).toBeNull();
  });
  it('rejects an invalid key, a long value and a repeated key', () => {
    expect(checkTag('Team', 'x', {})).toContain('lowercase');
    expect(checkTag('', 'x', {})).toContain('lowercase');
    expect(checkTag('k', 'v'.repeat(257), {})).toContain('256');
    expect(checkTag('team', 'x', { team: 'y' })).toContain('already');
  });
  it('rejects the 51st tag', () => {
    const fifty = Object.fromEntries(Array.from({ length: 50 }, (_, i) => [`k${i}`, '']));
    expect(checkTag('extra', 'x', fifty)).toContain('50');
  });
});
