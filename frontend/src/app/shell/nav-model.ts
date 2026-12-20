import type { SideNavigationProps } from '@cloudscape-design/components/side-navigation';
import { NAV } from './nav';

export interface Crumb {
  text: string;
  href: string;
}

/** The menu as Cloudscape side navigation items. */
export function sideNavItems(): SideNavigationProps.Item[] {
  return NAV.map((entry): SideNavigationProps.Item => {
    if (entry.kind === 'link') return { type: 'link', text: entry.label, href: entry.path };
    return {
      type: 'section',
      text: entry.label,
      defaultExpanded: true,
      items: entry.items.map((i) => ({ type: 'link', text: i.label, href: i.path })),
    };
  });
}

const HOME: Crumb = { text: 'Tracersaurus', href: '/' };

function title(segment: string): string {
  return segment.charAt(0).toUpperCase() + segment.slice(1).replaceAll('-', ' ');
}

/** Breadcrumbs for a URL: product, menu section, page, and "Details" below a page. */
export function breadcrumbsFor(url: string): Crumb[] {
  const path = url.split(/[?#]/)[0] || '/';
  if (path === '/') return [HOME];
  const segments = path.split('/').filter(Boolean);
  const top = `/${segments[0]}`;
  const crumbs: Crumb[] = [HOME];
  let found = false;
  for (const entry of NAV) {
    if (entry.kind === 'link' && entry.path === top) {
      crumbs.push({ text: entry.label, href: entry.path });
      found = true;
    } else if (entry.kind === 'category') {
      const item = entry.items.find((i) => i.path === top);
      if (item) {
        crumbs.push({ text: entry.label, href: entry.items[0].path });
        crumbs.push({ text: item.label, href: item.path });
        found = true;
      }
    }
  }
  if (!found) crumbs.push({ text: title(segments[0]), href: top });
  if (segments.length > 1) crumbs.push({ text: 'Details', href: path });
  return crumbs;
}
