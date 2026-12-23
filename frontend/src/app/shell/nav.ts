export interface NavLink {
  kind: 'link';
  label: string;
  path: string;
  /** An iX icon name (`@siemens/ix-icons`). */
  icon: string;
  testId: string;
}

export interface NavCategory {
  kind: 'category';
  label: string;
  /** An iX icon name (`@siemens/ix-icons`). */
  icon: string;
  testId: string;
  items: readonly NavLink[];
}

export type NavEntry = NavLink | NavCategory;

export const NAV: readonly NavEntry[] = [
  { kind: 'link', label: 'Dashboard', path: '/', icon: 'home', testId: 'nav-dashboard' },
  {
    kind: 'category',
    label: 'Workspace',
    icon: 'project',
    testId: 'nav-workspace',
    items: [
      {
        kind: 'link',
        label: 'Projects',
        path: '/projects',
        icon: 'project',
        testId: 'nav-projects',
      },
      {
        kind: 'link',
        label: 'Services',
        path: '/services',
        icon: 'cogwheel',
        testId: 'nav-services',
      },
    ],
  },
  {
    kind: 'category',
    label: 'Release Management',
    icon: 'rocket',
    testId: 'nav-release-management',
    items: [
      {
        kind: 'link',
        label: 'Releases',
        path: '/releases',
        icon: 'rocket',
        testId: 'nav-releases',
      },
      {
        kind: 'link',
        label: 'Calendar',
        path: '/calendar',
        icon: 'calendar',
        testId: 'nav-calendar',
      },
    ],
  },
  { kind: 'link', label: 'Search', path: '/search', icon: 'search', testId: 'nav-search' },
  { kind: 'link', label: 'Audit log', path: '/audit', icon: 'history', testId: 'nav-audit' },
];
