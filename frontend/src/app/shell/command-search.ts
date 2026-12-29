import { Injectable, inject, signal } from '@angular/core';
import {
  COMMAND_SEARCH_API,
  type SearchData,
  type SearchService,
  type VersionHit,
  type VersionTerms,
} from '../api/command-search-api';
import { formatDate } from '../shared/dates';
import { NAV } from './nav';

/** The kinds of results, in the order of their tabs. */
export const KINDS = ['menu', 'command', 'project', 'service', 'version', 'train'] as const;
export type Kind = (typeof KINDS)[number];
export type Tab = 'all' | Kind;

export interface SearchItem {
  id: string;
  kind: Kind;
  label: string;
  description: string;
  /** The service of a version. */
  service?: string;
  /** The page the item opens, or `LOGOUT`. */
  href: string;
}

/** The one command that is not a page. */
export const LOGOUT = 'action:logout';
/** Opens the guided tour (REQ-NAV-005); not a page either. */
export const TOUR = 'action:tour';

export interface SearchContext {
  canWrite: boolean;
  /** The selected project. */
  project: string | undefined;
}

export type SearchStatus = 'finished' | 'loading' | 'error';

/** Results of one kind shown among all results; the tab of the kind shows more. */
const PER_KIND = 5;
/** Results shown in the tab of one kind. */
const PER_TAB = 50;
/** Matching services whose versions are read. */
const VERSION_SERVICES = 5;
/** The API searches text from two characters on. */
const MIN_CHARS = 2;
const FRESH_MS = 60_000;
const TYPING_MS = 250;
const NO_MATCH = 4;

const EMPTY: SearchData = { projects: [], services: [], trains: [] };

const MENU: readonly SearchItem[] = [
  ...NAV.flatMap((entry) =>
    entry.kind === 'link'
      ? [{ label: entry.label, href: entry.path, description: 'Menu' }]
      : entry.items.map((i) => ({ label: i.label, href: i.path, description: entry.label })),
  ),
  { label: 'User Profile', href: '/profile', description: 'Account' },
  { label: 'Settings', href: '/settings', description: 'Account' },
].map((m) => ({ ...m, id: `menu-${m.href}`, kind: 'menu' }));

function commands({ canWrite, project }: SearchContext): SearchItem[] {
  const list = [
    ...(canWrite
      ? [
          { label: 'New project', href: '/projects?new=1', description: 'Create a project' },
          { label: 'New service', href: '/services?new=1', description: 'Create a service' },
        ]
      : []),
    ...(canWrite && project
      ? [
          {
            label: 'New release train',
            href: `/projects/${project}/trains?new=1`,
            description: 'Create a release train in the selected project',
          },
        ]
      : []),
    ...(canWrite
      ? [{ label: 'Guided tour', href: TOUR, description: 'Set up a project step by step' }]
      : []),
    {
      label: 'Show late releases',
      href: '/releases?tab=dates&late=true',
      description: 'Releases behind their planned date',
    },
    {
      label: 'Explore dependencies',
      href: '/search?tab=explore',
      description: 'The dependency graph',
    },
    { label: 'Log out', href: LOGOUT, description: 'End the session' },
  ];
  return list.map((c) => ({ ...c, id: `command-${c.label}`, kind: 'command' }));
}

/** Everything the search can find, before the query. */
export function searchItems(
  data: SearchData,
  versions: readonly VersionHit[],
  context: SearchContext,
): SearchItem[] {
  const projectName = (id: string) => data.projects.find((p) => p.id === id)?.name ?? '';
  return [
    ...MENU,
    ...commands(context),
    ...data.projects.map((p) => ({
      id: `project-${p.id}`,
      kind: 'project' as const,
      label: p.name,
      description: 'Project',
      href: `/projects/${p.id}`,
    })),
    ...data.services.map((s) => ({
      id: `service-${s.id}`,
      kind: 'service' as const,
      label: s.name,
      description:
        `Service in ${s.projectName}` +
        (s.latestVersion ? ` · latest version ${s.latestVersion}` : ''),
      href: `/projects/${s.projectId}/services/${s.id}`,
    })),
    ...versions.map((v) => ({
      id: `version-${v.id}`,
      kind: 'version' as const,
      label: `${v.serviceName} ${v.version}`,
      service: v.serviceName,
      description: `Version in ${v.projectName ?? projectName(v.projectId)}`,
      href: `/projects/${v.projectId}/versions/${v.id}`,
    })),
    ...data.trains.map((t) => ({
      id: `train-${t.id}`,
      kind: 'train' as const,
      label: t.name,
      description:
        `Release train in ${projectName(t.projectId)} · ` +
        `${formatDate(t.startDate)} to ${formatDate(t.endDate)}`,
      href: `/projects/${t.projectId}/trains/${t.id}`,
    })),
  ];
}

const words = (query: string) => query.trim().toLowerCase().split(/\s+/).filter(Boolean);

/** 0 is the best match: the exact name, its start, a part of it, words anywhere in the entry. */
function rank(item: SearchItem, query: string): number {
  const all = words(query);
  const label = item.label.toLowerCase();
  const text = `${label} ${item.description.toLowerCase()}`;
  if (!all.every((w) => text.includes(w))) return NO_MATCH;
  const q = all.join(' ');
  if (label === q) return 0;
  if (label.startsWith(q)) return 1;
  return label.includes(q) ? 2 : 3;
}

/** Within a kind: the menu and the commands as listed, versions newest first, the rest by name. */
function byName(a: SearchItem, b: SearchItem): number {
  if (a.kind === 'menu' || a.kind === 'command') return 0;
  const natural = (x: string, y: string) => x.localeCompare(y, undefined, { numeric: true });
  return a.service && b.service
    ? natural(a.service, b.service) || natural(b.label, a.label)
    : natural(a.label, b.label);
}

function ranked(items: readonly SearchItem[], query: string): SearchItem[] {
  // Without a query the search offers where to go and what to do, not every service.
  if (!words(query).length) return [...items];
  return items
    .map((item) => ({ item, rank: rank(item, query) }))
    .filter((m) => m.rank < NO_MATCH)
    .sort(
      (a, b) =>
        a.rank - b.rank ||
        KINDS.indexOf(a.item.kind) - KINDS.indexOf(b.item.kind) ||
        byName(a.item, b.item),
    )
    .map((m) => m.item);
}

/** The results of a tab, the best match first. */
export function matches(items: readonly SearchItem[], query: string, tab: Tab): SearchItem[] {
  const found = ranked(items, query);
  if (tab !== 'all') return found.filter((i) => i.kind === tab).slice(0, PER_TAB);
  if (!words(query).length) return found.filter((i) => i.kind === 'menu' || i.kind === 'command');
  const seen = new Map<Kind, number>();
  return found.filter((i) => {
    const n = (seen.get(i.kind) ?? 0) + 1;
    seen.set(i.kind, n);
    return n <= PER_KIND;
  });
}

/** How many results each tab has in total. */
export function counts(items: readonly SearchItem[], query: string): Record<Tab, number> {
  const found = ranked(items, query);
  const of = (kind: Kind) => found.filter((i) => i.kind === kind).length;
  return {
    all: found.length,
    menu: of('menu'),
    command: of('command'),
    project: of('project'),
    service: of('service'),
    version: of('version'),
    train: of('train'),
  };
}

/** The rest of the first match's name, shown behind the typed text. */
export function completion(query: string, first: SearchItem | undefined): string {
  if (!query || !first?.label.toLowerCase().startsWith(query.toLowerCase())) return '';
  return first.label.slice(query.length);
}

/** What to ask the API for so that the versions a query means are among the answers. */
export function versionTerms(
  query: string,
  services: readonly SearchService[],
): VersionTerms | undefined {
  const all = words(query);
  const q = all.find((w) => /\d/.test(w) && w.length >= MIN_CHARS) ?? all.join(' ');
  if (q.length < MIN_CHARS) return undefined;
  const long = all.filter((w) => w.length >= MIN_CHARS);
  return {
    services: services
      .filter((s) => long.some((w) => s.name.toLowerCase().includes(w)))
      .slice(0, VERSION_SERVICES)
      .map((s) => s.id),
    q,
  };
}

/** The data of the global search. It is read when the search opens, not at startup. */
@Injectable({ providedIn: 'root' })
export class CommandSearch {
  private readonly api = inject(COMMAND_SEARCH_API);
  private readAt: number | undefined;
  private running: Promise<void> | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private query = '';
  private latest = 0;
  private readonly found = new Map<string, VersionHit>();
  readonly data = signal<SearchData>(EMPTY);
  /** Every version found so far; the query filters them. */
  readonly versions = signal<readonly VersionHit[]>([]);
  readonly status = signal<SearchStatus>('finished');

  /** Reads the data unless it is fresh. Called again, it repeats what failed. */
  open(): Promise<void> {
    if (this.readAt !== undefined && Date.now() - this.readAt < FRESH_MS) {
      if (this.status() === 'error') this.type(this.query);
      return Promise.resolve();
    }
    this.running ??= this.read().finally(() => (this.running = undefined));
    return this.running;
  }

  /** The query changed: look for its versions after a short pause. */
  type(query: string): void {
    this.query = query;
    clearTimeout(this.timer);
    const run = ++this.latest;
    // The services are needed to know whose versions to read; `read` calls again after it.
    if (this.readAt === undefined) return;
    const terms = versionTerms(query, this.data().services);
    this.status.set(terms ? 'loading' : 'finished');
    if (!terms) return;
    this.timer = setTimeout(() => void this.findVersions(terms, run), TYPING_MS);
  }

  private async findVersions(terms: VersionTerms, run: number): Promise<void> {
    let status: SearchStatus = 'finished';
    try {
      for (const hit of await this.api.versions(terms)) this.found.set(hit.id, hit);
      this.versions.set([...this.found.values()]);
    } catch {
      status = 'error';
    }
    // An older answer must not end the wait for the newest one.
    if (run === this.latest) this.status.set(status);
  }

  private async read(): Promise<void> {
    this.status.set('loading');
    try {
      this.data.set(await this.api.load());
      this.found.clear();
      this.readAt = Date.now();
      this.type(this.query);
    } catch {
      this.status.set('error');
    }
  }
}
