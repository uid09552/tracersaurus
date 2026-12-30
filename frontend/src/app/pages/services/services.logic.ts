/** Rules of the services table (a spreadsheet-like list of every service of the tenant). */

export interface ServiceRow {
  id: string;
  projectId: string;
  projectName: string;
  name: string;
  description: string;
  purl: string;
  /** `key=value` pairs, sorted, one text for display and search. */
  tags: string;
  tagMap: Record<string, string>;
  latestVersion: string;
  archived: boolean;
  createdAt: string;
}

export type Column = 'name' | 'project' | 'latestVersion' | 'purl' | 'createdAt';
export type SortKey = Column | `-${Column}`;

export interface Filters {
  q: string;
  /** A project ID, or empty for all projects. */
  project: string;
  includeArchived: boolean;
  sort: SortKey;
}

const COLUMNS: Column[] = ['name', 'project', 'latestVersion', 'purl', 'createdAt'];
const SORTS: SortKey[] = [...COLUMNS, ...COLUMNS.map((c) => `-${c}` as SortKey)];

type Params = { get(name: string): string | null };

export function readQuery(params: Params): Filters {
  return {
    q: params.get('q') ?? '',
    project: params.get('project') ?? '',
    includeArchived: params.get('includeArchived') === 'true',
    sort: SORTS.find((s) => s === params.get('sort')) ?? 'name',
  };
}

/** Router query params; `null` drops a parameter that has its default value. */
export function queryFor(f: Filters) {
  return {
    q: f.q || null,
    project: f.project || null,
    includeArchived: f.includeArchived ? 'true' : null,
    sort: f.sort === 'name' ? null : f.sort,
  };
}

export function nextSort(current: SortKey, column: Column): SortKey {
  return current === column ? (`-${column}` as SortKey) : column;
}

export function ariaSort(current: SortKey, column: Column): 'ascending' | 'descending' | 'none' {
  if (current === column) return 'ascending';
  return current === `-${column}` ? 'descending' : 'none';
}

const text = (row: ServiceRow, column: Column): string =>
  column === 'project' ? row.projectName : row[column];

/** The rows that match the filters, in the chosen order (ties by project and name). */
export function visibleRows(rows: ServiceRow[], f: Filters): ServiceRow[] {
  const needle = f.q.trim().toLowerCase();
  const kept = rows.filter(
    (r) =>
      (f.includeArchived || !r.archived) &&
      (!f.project || r.projectId === f.project) &&
      (!needle ||
        [r.name, r.projectName, r.description, r.purl, r.tags, r.latestVersion].some((v) =>
          v.toLowerCase().includes(needle),
        )),
  );
  const descending = f.sort.startsWith('-');
  const column = (descending ? f.sort.slice(1) : f.sort) as Column;
  return [...kept].sort((a, b) => {
    const order =
      text(a, column).localeCompare(text(b, column), 'en', { numeric: true }) ||
      a.projectName.localeCompare(b.projectName) ||
      a.name.localeCompare(b.name);
    return descending ? -order : order;
  });
}

export function tagText(tags: Record<string, string> | undefined): string {
  return Object.entries(tags ?? {})
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([key, value]) => `${key}=${value}`)
    .join(', ');
}

/** The parts of a staging board that say which version is in which stage. */
export interface StageBoard {
  stages: readonly { id: string; name: string }[];
  rows: readonly {
    serviceId: string;
    cells: readonly { stageId: string; latestReleased?: { version: string } }[];
  }[];
}

/** Per service: `stage version` for every stage that has one, in stage order (REQ-SVC-009). */
export function inStages(board: StageBoard): Record<string, string> {
  return Object.fromEntries(
    board.rows.map((row) => [
      row.serviceId,
      board.stages
        .flatMap((stage) => {
          const version = row.cells.find((c) => c.stageId === stage.id)?.latestReleased?.version;
          return version ? [`${stage.name} ${version}`] : [];
        })
        .join(' · '),
    ]),
  );
}
