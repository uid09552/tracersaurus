import { fieldErrors, parseLabels, queryFor, readQuery } from './projects.logic';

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
    expect(queryFor({ q: 'sho', labels: ['web', 'internal'] })).toEqual({
      q: 'sho',
      label: ['web', 'internal'],
    });
    expect(queryFor({ q: '', labels: [] })).toEqual({ q: null, label: null });
    const params = new URLSearchParams('q=sho&label=web&label=internal');
    expect(readQuery(params)).toEqual({ q: 'sho', labels: ['web', 'internal'] });
    expect(readQuery(new URLSearchParams(''))).toEqual({ q: '', labels: [] });
  });
});
