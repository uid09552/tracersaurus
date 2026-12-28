export type ReleasesTab = 'releases' | 'graph' | 'dates';
export type Query = Record<string, string>;
/** The graph uses the filters of Releases, so the two keep one set of parameters. */
type Group = 'releases' | 'dates';
export type Kept = Partial<Record<Group, Query>>;

export const TABS: { id: ReleasesTab; label: string }[] = [
  { id: 'releases', label: 'Releases' },
  { id: 'graph', label: 'Dependency graph' },
  { id: 'dates', label: 'Stage dates' },
];

/** The parameters of the Stage dates table: an address from before the tabs carries them. */
const DATES_PARAMS = ['from', 'to', 'q', 'state', 'late', 'includeArchived', 'sort'];
/** Kept on every tab: the chosen release and the app's shared project choice. */
const SHARED = ['release', 'project'];

export function tabOf(params: { get(name: string): string | null }): ReleasesTab {
  const tab = TABS.find((t) => t.id === params.get('tab'));
  if (tab) return tab.id;
  return DATES_PARAMS.some((p) => params.get(p) !== null) ? 'dates' : 'releases';
}

const groupOf = (tab: ReleasesTab): Group => (tab === 'dates' ? 'dates' : 'releases');

/**
 * The query after a change of tab. The URL carries only the parameters of its tab; those of the
 * tab that is left are kept in memory, so the filters are there again on return.
 */
export function switchTab(
  current: Query,
  to: ReleasesTab,
  kept: Kept,
): { params: Query; kept: Kept } {
  const tabParams = new URLSearchParams(current);
  const from = groupOf(tabOf(tabParams));
  if (from === groupOf(to)) return { params: { ...current, tab: to }, kept };
  const own = Object.fromEntries(
    Object.entries(current).filter(([k]) => k !== 'tab' && !SHARED.includes(k)),
  );
  const shared = Object.fromEntries(Object.entries(current).filter(([k]) => SHARED.includes(k)));
  return {
    params: { ...kept[groupOf(to)], ...shared, tab: to },
    kept: { ...kept, [from]: own },
  };
}
