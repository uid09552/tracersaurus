export interface NavItem {
  label: string;
  path: string;
  /** An iX icon name (`@siemens/ix-icons`). */
  icon: string;
  testId: string;
}

export const NAV: readonly NavItem[] = [
  { label: 'Dashboard', path: '/', icon: 'home', testId: 'nav-dashboard' },
  { label: 'Projects', path: '/projects', icon: 'project', testId: 'nav-projects' },
  { label: 'Releases', path: '/releases', icon: 'rocket', testId: 'nav-releases' },
  { label: 'Calendar', path: '/calendar', icon: 'calendar', testId: 'nav-calendar' },
  { label: 'Search', path: '/search', icon: 'search', testId: 'nav-search' },
  { label: 'Services', path: '/services', icon: 'cogwheel', testId: 'nav-services' },
];
