import {
  KeyboardEvent as ReactKeyboardEvent,
  SyntheticEvent,
  ReactNode,
  createElement as h,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import Icon, { type IconProps } from '@cloudscape-design/components/icon';
import {
  KINDS,
  type Kind,
  type SearchItem,
  type SearchStatus,
  type Tab,
  completion,
  counts,
  matches,
} from '../shell/command-search';

export interface CommandSearchProps {
  items: readonly SearchItem[];
  status: SearchStatus;
  /** The search opened, or the reader asked to try again. */
  onOpen: () => void;
  onType: (query: string) => void;
}

interface PaletteProps extends CommandSearchProps {
  open: boolean;
  onClose: () => void;
  onChoose: (item: SearchItem) => void;
}

const TABS: Record<Tab, string> = {
  all: 'All results',
  menu: 'Menu',
  command: 'Commands',
  project: 'Projects',
  service: 'Services',
  version: 'Versions',
  train: 'Release trains',
};
const ICONS: Record<Kind, IconProps.Name> = {
  menu: 'menu',
  command: 'command-prompt',
  project: 'folder',
  service: 'settings',
  version: 'file',
  train: 'calendar',
};
const SHORTCUT = /mac|iphone|ipad/i.test(navigator.userAgent) ? '⌘K' : 'Ctrl K';
const PLACEHOLDER = 'Search or run a command';

const dialogOpen = () =>
  [...document.querySelectorAll('[role="dialog"]')].some((d) => d.getClientRects().length > 0);

/** Ctrl+K or ⌘K opens and closes the search on every page, but not over another dialog. */
export function useSearchShortcut(enabled: boolean, open: boolean, toggle: () => void): void {
  useEffect(() => {
    if (!enabled) return undefined;
    const onKey = (e: KeyboardEvent) => {
      const combo = (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey;
      if (!combo || e.key.toLowerCase() !== 'k' || (!open && dialogOpen())) return;
      e.preventDefault();
      toggle();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  });
}

/** The field in the top navigation. It only opens the search. */
export function SearchTrigger({ onOpen }: { onOpen: () => void }): ReactNode {
  return h(
    'button',
    {
      type: 'button',
      className: 'command-trigger',
      'aria-haspopup': 'dialog',
      'aria-keyshortcuts': 'Control+K Meta+K',
      onClick: onOpen,
    },
    h(Icon, { name: 'search' }),
    h('span', { className: 'command-trigger-text' }, PLACEHOLDER),
    h('kbd', { 'aria-hidden': true }, SHORTCUT),
  );
}

function statusText(p: PaletteProps, shown: number): string {
  if (p.status === 'loading') return 'Searching…';
  if (p.status === 'error') return 'Some results could not be loaded.';
  if (shown === 0) return 'No results';
  return `${shown} ${shown === 1 ? 'result' : 'results'} shown`;
}

/** The search dialog: a field, a tab per kind of result, and the results. */
export function CommandPalette(p: PaletteProps): ReactNode {
  const dialog = useRef<HTMLDialogElement | null>(null);
  const list = useRef<HTMLDivElement | null>(null);
  const [query, setQuery] = useState('');
  const [tab, setTab] = useState<Tab>('all');
  const [active, setActive] = useState(0);
  const shown = useMemo(() => matches(p.items, query, tab), [p.items, query, tab]);
  const total = useMemo(() => counts(p.items, query), [p.items, query]);
  // While searching, kinds without a result are left out.
  const tabs = (['all', ...KINDS] as const).filter(
    (t) => t === 'all' || t === tab || !query.trim() || total[t] > 0,
  );
  const current = Math.min(active, shown.length - 1);
  const rest = completion(query, shown[0]);

  useEffect(() => {
    const el = dialog.current;
    if (p.open && !el?.open) {
      setQuery('');
      setTab('all');
      setActive(0);
      el?.showModal();
    } else if (!p.open && el?.open) {
      el.close();
    }
  }, [p.open]);

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [current, shown]);

  const type = (text: string) => {
    setQuery(text);
    setActive(0);
    p.onType(text);
  };
  const onKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    const n = shown.length;
    if (e.key === 'ArrowDown' && n) setActive((current + 1) % n);
    else if (e.key === 'ArrowUp' && n) setActive((current - 1 + n) % n);
    else if (e.key === 'Enter' && n) p.onChoose(shown[current]);
    else if (e.key === 'ArrowRight' && rest && e.currentTarget.selectionStart === query.length) {
      type(query + rest);
    } else return;
    e.preventDefault();
  };

  return h(
    'dialog',
    {
      ref: dialog,
      className: 'command-palette',
      'aria-label': 'Search',
      // Escape would close the dialog before `open` says so, and a Ctrl+K in
      // between would then close it again instead of opening it.
      onCancel: (e: SyntheticEvent) => {
        e.preventDefault();
        p.onClose();
      },
      // `close` arrives late: ignore one that the search was reopened after.
      onClose: () => {
        if (!dialog.current?.open) p.onClose();
      },
      // The dialog has no padding, so a click on the element itself is on the backdrop.
      onClick: (e) => {
        if (e.target === dialog.current) p.onClose();
      },
    },
    h(
      'div',
      { className: 'command-field' },
      h(Icon, { name: 'search' }),
      h(
        'div',
        { className: 'command-input' },
        h(
          'span',
          { className: 'command-completion', 'aria-hidden': true },
          h('span', null, query),
          rest,
        ),
        h('input', {
          type: 'text',
          value: query,
          placeholder: PLACEHOLDER,
          autoFocus: true,
          autoComplete: 'off',
          spellCheck: false,
          maxLength: 100,
          role: 'combobox',
          'aria-label': PLACEHOLDER,
          'aria-expanded': true,
          'aria-autocomplete': 'list',
          'aria-controls': 'command-results',
          'aria-activedescendant': shown.length ? `command-${shown[current].id}` : undefined,
          onChange: (e) => type(e.target.value),
          onKeyDown,
        }),
      ),
      h('kbd', { 'aria-hidden': true }, 'Esc'),
    ),
    h(
      'div',
      { className: 'command-tabs', role: 'group', 'aria-label': 'Kind of result' },
      tabs.map((t) =>
        h(
          'button',
          {
            key: t,
            type: 'button',
            'aria-pressed': tab === t,
            onClick: () => {
              setTab(t);
              setActive(0);
            },
          },
          TABS[t],
          query.trim() ? h('span', { className: 'command-count' }, total[t]) : null,
        ),
      ),
    ),
    h(
      'div',
      {
        className: 'command-results',
        id: 'command-results',
        role: 'listbox',
        'aria-label': TABS[tab],
        ref: list,
      },
      shown.map((item, i) =>
        h(
          'div',
          {
            key: item.id,
            id: `command-${item.id}`,
            role: 'option',
            'aria-selected': i === current,
            className: 'command-item',
            onMouseMove: () => setActive(i),
            onClick: () => p.onChoose(item),
          },
          h('span', { className: 'command-icon' }, h(Icon, { name: ICONS[item.kind] })),
          h(
            'span',
            { className: 'command-text' },
            h('strong', null, item.label),
            h('span', null, item.description),
          ),
        ),
      ),
    ),
    h(
      'div',
      { className: 'command-status' },
      h('span', { role: 'status' }, statusText(p, shown.length)),
      p.status === 'error'
        ? h('button', { type: 'button', onClick: p.onOpen }, 'Retry')
        : h(
            'span',
            { className: 'command-hints', 'aria-hidden': true },
            '↑↓ to choose · Enter to open · → to complete',
          ),
    ),
  );
}
