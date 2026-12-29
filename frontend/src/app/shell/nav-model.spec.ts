import { describe, expect, it } from 'vitest';
import { breadcrumbsFor, detailCrumbs, sideNavItems, trailOrigin } from './nav-model';

describe('side navigation items', () => {
  it('lists the dashboard, two sections, search and the audit log', () => {
    const items = sideNavItems();
    expect(
      items.map((i) =>
        i.type === 'link' ? i.text : i.type === 'section' ? `${i.text} (section)` : '',
      ),
    ).toEqual([
      'Dashboard',
      'Workspace (section)',
      'Release Management (section)',
      'Search',
      'Audit log',
    ]);
  });

  it('puts Projects and Services under Workspace', () => {
    const workspace = sideNavItems()[1];
    expect(workspace.type).toBe('section');
    if (workspace.type !== 'section') return;
    expect(workspace.items.map((i) => (i.type === 'link' ? i.href : ''))).toEqual([
      '/projects',
      '/services',
    ]);
  });
});

describe('breadcrumbs', () => {
  const home = { text: 'Tracersaurus', href: '/' };
  it('has only the product on the dashboard', () => {
    expect(breadcrumbsFor('/')).toEqual([home]);
  });
  it('names the section and the page', () => {
    expect(breadcrumbsFor('/services')).toEqual([
      home,
      { text: 'Workspace', href: '/projects' },
      { text: 'Services', href: '/services' },
    ]);
  });
  it('keeps a top-level page without a section', () => {
    expect(breadcrumbsFor('/search')).toEqual([home, { text: 'Search', href: '/search' }]);
  });
  it('adds a detail crumb on a sub route and ignores the query', () => {
    expect(breadcrumbsFor('/projects/p1?x=1')).toEqual([
      home,
      { text: 'Workspace', href: '/projects' },
      { text: 'Projects', href: '/projects' },
      { text: 'Details', href: '/projects/p1' },
    ]);
  });
  it('titles pages that are not in the menu by their path', () => {
    expect(breadcrumbsFor('/settings')).toEqual([home, { text: 'Settings', href: '/settings' }]);
  });
});

describe('the trail through service and version (REQ-NAV-008)', () => {
  const releases = '/releases?status=open';
  const service = { text: 'checkout', href: '/projects/p1/services/s1' };
  const version = { text: '3.4.0', href: '/projects/p1/versions/v1' };

  it('starts at the releases page it was opened from, with its filters', () => {
    expect(trailOrigin(null, releases)).toBe(releases);
  });
  it('keeps the start between the service and version pages', () => {
    expect(trailOrigin(releases, version.href)).toBe(releases);
    expect(trailOrigin(releases, service.href)).toBe(releases);
    expect(trailOrigin(releases, `${service.href}/versions`)).toBe(releases);
  });
  it('has no start after a reload or from another page', () => {
    expect(trailOrigin(releases, null)).toBeNull();
    expect(trailOrigin(releases, '/calendar')).toBeNull();
  });
  it('leads through Releases', () => {
    expect(detailCrumbs(releases, service, version).map((c) => [c.text, c.href])).toEqual([
      ['Tracersaurus', '/'],
      ['Release Management', '/releases'],
      ['Releases', releases],
      ['checkout', service.href],
      ['3.4.0', version.href],
    ]);
  });
  it('else leads through Workspace and Services', () => {
    expect(detailCrumbs(null, service).map((c) => c.text)).toEqual([
      'Tracersaurus',
      'Workspace',
      'Services',
      'checkout',
    ]);
  });
});
