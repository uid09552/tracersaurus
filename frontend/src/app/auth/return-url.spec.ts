import { safeReturnUrl } from './return-url';

describe('safeReturnUrl', () => {
  it('keeps an in-app path with query and fragment', () => {
    expect(safeReturnUrl('/projects?project=1#x')).toBe('/projects?project=1#x');
  });

  it.each([
    'https://evil.example/',
    '//evil.example/',
    '/\\evil.example',
    'javascript:alert(1)',
    '',
    undefined,
  ])('falls back to the start page for %s', (value) => {
    expect(safeReturnUrl(value as string | undefined)).toBe('/');
  });

  it('never returns to the callback route', () => {
    expect(safeReturnUrl('/auth/callback?code=x')).toBe('/');
  });
});
