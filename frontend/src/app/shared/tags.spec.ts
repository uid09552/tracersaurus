import { describe, expect, it } from 'vitest';
import { linkOf, tagViews } from './tags';

/** REQ-REL-007: a tag is a link only when its whole value is an http or https address. */
describe('linkOf', () => {
  it.each([
    ['https://wiki.example/r/34', 'wiki.example'],
    ['http://ci.example:8080/42', 'ci.example:8080'],
    ['https://wiki.example', 'wiki.example'],
    ['https://wiki.example/a?b=1&c=%20#d', 'wiki.example'],
    ['https://wiki.example/users/@sam', 'wiki.example'],
    ['https://wiki.example?to=a@b', 'wiki.example'],
    ['https://wiki.example#a@b', 'wiki.example'],
    // A look-alike name shows in its xn-- form (the first letter is Cyrillic).
    ['https://\u0430pple.example/x', 'xn--pple-43d.example'],
    ['https://[2001:db8::1]:8443/x', '[2001:db8::1]:8443'],
  ])('%s is a link to %s', (value, host) => {
    expect(linkOf(value)?.host).toBe(host);
  });

  it.each([
    'javascript:alert(1)',
    'data:text/html,hi',
    'ftp://files.example',
    '//evil.example',
    'https:evil.example',
    'https:/evil.example',
    'https://',
    'https:///evil.example',
    'https://user:pw@example.org',
    'https://@evil.example',
    'https://user@evil.example/x',
    'see https://wiki.example',
    'https://wiki.example now',
    ' https://wiki.example',
    'https://wiki.example\n',
    'https://wiki.example/a\tb',
    'https://wiki.example/a\u00a0b',
    '4f2a9c1',
    '',
    'HTTPS://wiki.example',
    'Http://wiki.example',
    'https://wiki.example/\u0000',
    'https://wiki.example/\u007f',
    'https://wiki.example/\u0085',
    'https://wiki.example/\u202egpj.exe',
    'https://wiki.example/\u2066x',
    'https://wiki.example/\u200f',
    'https://wiki.example/\u200bx',
    'https://wiki.example/"x',
    "https://wiki.example/'x",
    'https://wiki.example/`x',
    'https://wiki.example/<x>',
    'https://evil.example\\@wiki.example',
    'https:\\\\wiki.example',
    'https://wiki example/',
    'https://[oops',
    'https://exa%20mple.org',
  ])('%j stays text', (value) => {
    expect(linkOf(value)).toBeNull();
  });
});

describe('tagViews', () => {
  it('puts links first, then orders by key', () => {
    const views = tagViews({
      team: 'checkout',
      docs: 'https://wiki.example/d',
      commit: '4f2a9c1',
      ci: 'https://ci.example/b',
    });
    expect(views.map((t) => t.label)).toEqual([
      'ci · ci.example',
      'docs · wiki.example',
      'commit: 4f2a9c1',
      'team: checkout',
    ]);
    expect(views[0].href).toBe('https://ci.example/b');
    expect(views[2].href).toBeUndefined();
  });

  it('binds the parsed address and shows the parsed host', () => {
    expect(tagViews({ 'github.com/acme': 'https://EVIL.example' })[0]).toEqual({
      key: 'github.com/acme',
      value: 'https://EVIL.example',
      href: 'https://evil.example/',
      label: 'github.com/acme · evil.example',
    });
  });
});
