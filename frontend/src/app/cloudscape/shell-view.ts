import {
  ReactNode,
  SyntheticEvent,
  createElement as h,
  useCallback,
  useRef,
  useState,
} from 'react';
import { Root, createRoot } from 'react-dom/client';
import { Mode, applyMode } from '@cloudscape-design/global-styles';
import AppLayout from '@cloudscape-design/components/app-layout';
import BreadcrumbGroup from '@cloudscape-design/components/breadcrumb-group';
import Flashbar from '@cloudscape-design/components/flashbar';
import SideNavigation, { SideNavigationProps } from '@cloudscape-design/components/side-navigation';
import TopNavigation from '@cloudscape-design/components/top-navigation';
import {
  CommandPalette,
  type CommandSearchProps,
  SearchTrigger,
  useSearchShortcut,
} from './command-search-view';

import { LOGOUT, type SearchItem } from '../shell/command-search';
import { readNavOpen, storeNavOpen } from '../shell/nav-state';

/** What the Angular shell tells the Cloudscape layout. */
export interface ShellProps {
  title: string;
  userName: string;
  canWrite: boolean;
  projects: readonly { id: string; name: string }[];
  selectedProject: string | undefined;
  nav: readonly SideNavigationProps.Item[];
  activeHref: string;
  breadcrumbs: readonly { text: string; href: string }[];
  devMode: boolean;
  /** The global search, or `null` when the caller has no session. */
  search: CommandSearchProps | null;
  onNavigate: (href: string) => void;
  onSelectProject: (id: string) => void;
  onNewProject: () => void;
  onProfile: (id: 'menu-user-profile' | 'menu-settings' | 'menu-logout') => void;
  /** Called with the element that hosts the routed page. */
  onContentHost: (el: HTMLElement | null) => void;
}

/** Same-tab clicks navigate inside the app; modified clicks keep the browser behavior. */
function follow(go: (href: string) => void) {
  return (e: CustomEvent<{ href?: string; external?: boolean }>) => {
    const d = e.detail;
    if (d.href && !d.external) {
      e.preventDefault();
      go(d.href);
    }
  };
}

function Shell(p: ShellProps): ReactNode {
  const [searching, setSearching] = useState(false);
  const [navOpen, setNavOpen] = useState(readNavOpen);
  const openSearch = () => {
    setSearching(true);
    p.search?.onOpen();
    p.search?.onType('');
  };
  useSearchShortcut(p.search !== null, searching, () =>
    searching ? setSearching(false) : openSearch(),
  );
  const content = useRef<HTMLDivElement | null>(null);
  // Stable, so React does not detach and attach the routed page on every render.
  const { onContentHost } = p;
  const contentRef = useCallback(
    (el: HTMLDivElement | null) => {
      content.current = el;
      onContentHost(el);
    },
    [onContentHost],
  );
  const choose = (item: SearchItem) => {
    setSearching(false);
    if (item.href === LOGOUT) return p.onProfile('menu-logout');
    p.onNavigate(item.href);
    // The dialog gives the focus back when it closes; the reader goes on in the page.
    requestAnimationFrame(() => content.current?.focus());
  };
  // On a narrow screen Cloudscape shows an icon that would unfold the field: open the search instead.
  const onSearchIcon = (e: SyntheticEvent) => {
    if (!(e.target as Element).closest('[data-utility-special="search"]')) return;
    if (e.nativeEvent instanceof KeyboardEvent && !['Enter', ' '].includes(e.nativeEvent.key)) {
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    openSearch();
  };
  const project = p.projects.find((x) => x.id === p.selectedProject);
  const go = follow(p.onNavigate);
  const utilities = [
    ...(p.canWrite
      ? [
          {
            type: 'button' as const,
            text: 'New project',
            iconName: 'add-plus' as const,
            onClick: () => p.onNewProject(),
          },
        ]
      : []),
    {
      type: 'menu-dropdown' as const,
      text: project ? `Project: ${project.name}` : 'Select project',
      ariaLabel: project ? `Project: ${project.name}` : 'Select project',
      items: p.projects.map((x) => ({ id: x.id, text: x.name })),
      onItemClick: (e: CustomEvent<{ id: string }>) => p.onSelectProject(e.detail.id),
    },
    {
      type: 'menu-dropdown' as const,
      text: p.userName,
      description: undefined,
      iconName: 'user-profile' as const,
      ariaLabel: p.userName,
      items: [
        { id: 'menu-user-profile', text: 'User Profile' },
        { id: 'menu-settings', text: 'Settings' },
        { id: 'menu-logout', text: 'Logout' },
      ],
      onItemClick: (e: CustomEvent<{ id: string }>) =>
        p.onProfile(e.detail.id as Parameters<ShellProps['onProfile']>[0]),
    },
  ];
  return h(
    'div',
    null,
    h(
      'div',
      {
        id: 'top-nav',
        style: { position: 'sticky', top: 0, zIndex: 1002 },
        onClickCapture: onSearchIcon,
        onKeyDownCapture: onSearchIcon,
      },
      h(TopNavigation, {
        identity: { title: p.title, href: '/', onFollow: go },
        utilities,
        search: p.search ? h(SearchTrigger, { onOpen: openSearch }) : undefined,
        i18nStrings: {
          searchIconAriaLabel: 'Search or run a command',
          searchDismissIconAriaLabel: 'Close search',
        },
      }),
    ),
    p.search
      ? h(CommandPalette, {
          ...p.search,
          open: searching,
          onClose: () => setSearching(false),
          onChoose: choose,
        })
      : null,
    h(AppLayout, {
      headerSelector: '#top-nav',
      toolsHide: true,
      navigationOpen: navOpen,
      onNavigationChange: (e: { detail: { open: boolean } }) => {
        setNavOpen(e.detail.open);
        storeNavOpen(e.detail.open);
      },
      // Timelines and tables use the whole window (REQ-DSH-047).
      maxContentWidth: Number.MAX_VALUE,
      ariaLabels: {
        navigation: 'Main navigation',
        navigationClose: 'Close navigation',
        navigationToggle: 'Open navigation',
      },
      navigation: h(SideNavigation, {
        header: { text: p.title, href: '/' },
        activeHref: p.activeHref,
        items: p.nav as SideNavigationProps.Item[],
        onFollow: go,
      }),
      breadcrumbs: h(BreadcrumbGroup, {
        items: [...p.breadcrumbs],
        onFollow: go,
        ariaLabel: 'Breadcrumbs',
      }),
      notifications: p.devMode
        ? h(Flashbar, {
            items: [
              {
                type: 'warning',
                content: 'Dev mode: authorization is disabled',
                id: 'dev-mode',
              },
            ],
          })
        : undefined,
      content: h('div', { ref: contentRef, tabIndex: -1, style: { outline: 'none' } }),
    }),
  );
}

export interface ShellHandle {
  render(props: ShellProps): void;
  destroy(): void;
}

/** Mounts the layout into `host`, in the color scheme of the page (light by default). */
export function mountShell(host: HTMLElement): ShellHandle {
  applyMode(document.documentElement.dataset['ixColorSchema'] === 'dark' ? Mode.Dark : Mode.Light);
  const root: Root = createRoot(host);
  return {
    render: (props) => root.render(h(Shell, props)),
    destroy: () => root.unmount(),
  };
}
