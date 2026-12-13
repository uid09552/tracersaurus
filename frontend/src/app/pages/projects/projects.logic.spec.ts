import {
  ariaSort,
  fieldErrors,
  nextSort,
  parseLabels,
  queryFor,
  readQuery,
} from './projects.logic';

describe('project form logic', () => {
  it('splits labels on commas and spaces and drops empties', () => {
    expect(parseLabels(' web, payments  internal ,,')).toEqual(['web', 'payments', 'internal']);
    expect(parseLabels('')).toEqual([]);
  });

  it('maps problem pointers to form fields', () => {
    const errors = fieldErrors([
      { pointer: '/name', message: 'must not be empty' },
      { pointer: '/labels/2', message: 'invalid label' },
      { pointer: '/labels', message: 'at most 20 labels' },
      { pointer: '', message: 'unknown field `owner`' },
    ]);
    expect(errors['name']).toBe('must not be empty');
    expect(errors['labels']).toBe('invalid label');
    expect(errors['form']).toBe('unknown field `owner`');
  });

  it('keeps search and label filters in the URL query and reads them back', () => {
    expect(queryFor({ q: 'sho', labels: ['web', 'internal'], sort: 'name' })).toEqual({
      q: 'sho',
      label: ['web', 'internal'],
      sort: null,
    });
    expect(queryFor({ q: '', labels: [], sort: '-createdAt' })).toEqual({
      q: null,
      label: null,
      sort: '-createdAt',
    });
    const params = new URLSearchParams('q=sho&label=web&label=internal');
    expect(readQuery(params)).toEqual({
      q: 'sho',
      labels: ['web', 'internal'],
      sort: 'name',
    });
    expect(readQuery(new URLSearchParams(''))).toEqual({ q: '', labels: [], sort: 'name' });
    expect(readQuery(new URLSearchParams('sort=-createdAt')).sort).toBe('-createdAt');
    expect(readQuery(new URLSearchParams('sort=bogus')).sort).toBe('name');
  });

  it('flips a sorted column and starts a new one ascending', () => {
    expect(nextSort('name', 'name')).toBe('-name');
    expect(nextSort('-name', 'name')).toBe('name');
    expect(nextSort('name', 'createdAt')).toBe('createdAt');
    expect(ariaSort('-createdAt', 'createdAt')).toBe('descending');
    expect(ariaSort('name', 'createdAt')).toBe('none');
  });
});
