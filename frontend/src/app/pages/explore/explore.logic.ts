/**
 * Pure rules of the explore graph (REQ-PKG-006 to REQ-PKG-009): the time range, the nodes and links,
 * what belongs to a selected release or stage, and the details of a node.
 */
import { formatDate } from '../../shared/dates';

export const MONTHS = [3, 6, 12] as const;
export type Months = (typeof MONTHS)[number];

export function monthsOf(value: string | null): Months {
  return MONTHS.find((m) => String(m) === value) ?? 3;
}

/** From the same day `months` months before `today` (cut to the month's length) to `today`. */
export function rangeFor(months: Months, today: string): { from: string; to: string } {
  const [year, month, day] = today.split('-').map(Number);
  const length = new Date(Date.UTC(year, month - months, 0)).getUTCDate();
  const from = new Date(Date.UTC(year, month - 1 - months, Math.min(day, length)));
  return { from: from.toISOString().slice(0, 10), to: today };
}

export interface VersionLike {
  id: string;
  projectId: string;
  serviceName?: string;
  version: string;
  releasedAt?: string;
  stages: {
    stageId: string;
    stageName: string;
    state: string;
    plannedDate?: string;
    actualAt?: string;
    rolledBackAt?: string;
  }[];
}

export interface TrainLike {
  id: string;
  projectId: string;
  name: string;
  startDate?: string;
  endDate?: string;
  description?: string;
}

export interface MilestoneLike {
  name: string;
  plannedDate: string;
  reachedAt?: string;
}

export interface DependencyLike {
  target:
    | {
        kind: 'serviceVersion';
        serviceVersionId: string;
        projectId: string;
        serviceName: string;
        version: string;
      }
    | { kind: 'package'; packageId: string; name: string; version?: string };
}

export interface ExploreData {
  releases: {
    train: TrainLike;
    milestones?: MilestoneLike[];
    members: VersionLike[];
  }[];
  /** Direct dependencies by service version ID. */
  dependencies: Map<string, DependencyLike[]>;
  /** Sub-components by package ID, loaded when a package is expanded. */
  children: Map<string, DependencyLike[]>;
}

export type NodeKind = 'release' | 'stage' | 'service' | 'sub-service' | 'component';

export interface GraphNode {
  id: string;
  kind: NodeKind;
  label: string;
  /** What a card shows in big letters and as a badge: the service and its version. */
  name?: string;
  badge?: string;
  /** A second line on the card: for a stage, the dates its services reach it. */
  subtitle?: string;
  /** The page of the node, when it has one. */
  href?: string;
  /** For a service: its version. For a package: the version it was reached from. */
  versionId?: string;
  packageId?: string;
}

export interface GraphLink {
  source: string;
  target: string;
  /** The link of a rolled back version to its stage, shown dashed. */
  rolledBack?: true;
}

export interface Graph {
  nodes: GraphNode[];
  links: GraphLink[];
}

export function buildGraph(data: ExploreData, expanded: ReadonlySet<string>): Graph {
  const nodes = new Map<string, GraphNode>();
  const links = new Map<string, GraphLink>();
  const add = (node: GraphNode) => {
    if (!nodes.has(node.id)) nodes.set(node.id, node);
    return node.id;
  };
  const link = (source: string, target: string, rolledBack = false) =>
    links.set(`${source}>${target}`, { source, target, ...(rolledBack && { rolledBack: true }) });
  const versionNode = (
    kind: NodeKind,
    id: string,
    projectId: string,
    name: string,
    version: string,
  ) =>
    add({
      id: `version:${id}`,
      kind,
      label: `${name} ${version}`,
      name,
      badge: version,
      href: `/projects/${projectId}/versions/${id}`,
      versionId: id,
    });

  const stageDates = new Map<string, string[]>();
  // Members first, so a version that is in a release stays a service even if it is also a dependency.
  const queue: string[] = [];
  for (const { train, members } of data.releases) {
    const release = add({
      id: `release:${train.id}`,
      kind: 'release',
      label: train.name,
      href: `/projects/${train.projectId}/trains/${train.id}`,
    });
    for (const m of members) {
      const id = versionNode('service', m.id, m.projectId, m.serviceName ?? '', m.version);
      link(release, id);
      queue.push(m.id);
      for (const s of m.stages) {
        if (s.state !== 'released' && s.state !== 'planned') continue;
        const stageId = add({ id: `stage:${s.stageId}`, kind: 'stage', label: s.stageName });
        link(id, stageId, !!s.rolledBackAt);
        const date = (s.state === 'released' ? s.actualAt : undefined) ?? s.plannedDate;
        if (date)
          stageDates.set(`stage:${s.stageId}`, [
            ...(stageDates.get(`stage:${s.stageId}`) ?? []),
            date.slice(0, 10),
          ]);
      }
    }
  }

  for (const [id, dates] of stageDates) {
    const sorted = dates.sort();
    const [first, last] = [formatDate(sorted[0]), formatDate(sorted[sorted.length - 1])];
    nodes.get(id)!.subtitle = first === last ? first : `${first} – ${last}`;
  }

  const seen = new Set<string>();
  const packages: { from: string; versionId: string; deps: DependencyLike[] }[] = [];
  for (let i = 0; i < queue.length; i++) {
    const versionId = queue[i];
    if (seen.has(versionId)) continue;
    seen.add(versionId);
    const from = `version:${versionId}`;
    const deps = data.dependencies.get(versionId) ?? [];
    for (const { target } of deps) {
      if (target.kind !== 'serviceVersion') continue;
      const t = target;
      link(
        from,
        versionNode('sub-service', t.serviceVersionId, t.projectId, t.serviceName, t.version),
      );
      queue.push(t.serviceVersionId);
    }
    if (expanded.has(from)) packages.push({ from, versionId, deps });
  }

  // Packages only below expanded nodes: one SBOM can hold thousands.
  const opened = new Set<string>();
  while (packages.length > 0) {
    const { from, versionId, deps } = packages.shift()!;
    for (const { target } of deps) {
      if (target.kind !== 'package') continue;
      const id = add({
        id: `package:${target.packageId}`,
        kind: 'component',
        label: target.version ? `${target.name} ${target.version}` : target.name,
        name: target.name,
        badge: target.version,
        href: `/search?package=${target.packageId}`,
        versionId,
        packageId: target.packageId,
      });
      link(from, id);
      if (expanded.has(id) && !opened.has(id)) {
        opened.add(id);
        packages.push({ from: id, versionId, deps: data.children.get(target.packageId) ?? [] });
      }
    }
  }

  return { nodes: [...nodes.values()], links: [...links.values()] };
}

/**
 * The nodes and links that belong to a selected release or stage; everything else is grayed out.
 * A release: its services, their stages and what they depend on. A stage: the services in it, their
 * releases and what they depend on. Null when nothing is to be grayed out.
 */
export function pathOf(
  graph: Graph,
  id: string | null,
): { nodes: Set<string>; links: Set<string> } | null {
  const start = graph.nodes.find((n) => n.id === id);
  if (start?.kind !== 'release' && start?.kind !== 'stage') return null;

  const kind = new Map(graph.nodes.map((n) => [n.id, n.kind]));
  const nodes = new Set([start.id]);
  const links = new Set<string>();
  const take = (l: GraphLink, node: string) => {
    links.add(`${l.source}>${l.target}`);
    nodes.add(node);
  };

  const services: string[] = [];
  for (const l of graph.links) {
    if (start.kind === 'release' && l.source === start.id) {
      take(l, l.target);
      services.push(l.target);
    } else if (start.kind === 'stage' && l.target === start.id) {
      take(l, l.source);
      services.push(l.source);
    }
  }
  const inPath = new Set(services);
  for (const l of graph.links) {
    if (!inPath.has(l.target)) continue;
    if (start.kind === 'stage' && kind.get(l.source) === 'release') take(l, l.source);
  }

  const queue = [...services];
  const seen = new Set(queue);
  for (let i = 0; i < queue.length; i++) {
    for (const l of graph.links) {
      if (l.source !== queue[i]) continue;
      if (kind.get(l.target) === 'stage') {
        if (start.kind === 'release') take(l, l.target);
        continue;
      }
      take(l, l.target);
      if (!seen.has(l.target)) {
        seen.add(l.target);
        queue.push(l.target);
      }
    }
  }
  return { nodes, links };
}

export interface Detail {
  term: string;
  value: string;
}

function inStage(stage: VersionLike['stages'][number]): string {
  const planned = formatDate(stage.plannedDate);
  switch (stage.state) {
    case 'released': {
      if (stage.rolledBackAt) {
        const released = stage.actualAt ? ` (released ${formatDate(stage.actualAt)})` : '';
        return `Rolled back ${formatDate(stage.rolledBackAt)}${released}`;
      }
      const released = stage.actualAt ? `Released ${formatDate(stage.actualAt)}` : 'Released';
      return planned ? `${released} (planned ${planned})` : released;
    }
    case 'planned':
      return planned ? `Planned ${planned}` : 'Planned';
    case 'skipped':
      return 'Skipped';
    default:
      return 'Not planned';
  }
}

/** What the details panel says about a node, dates included. */
export function detailsOf(node: GraphNode, data: ExploreData): Detail[] {
  const rows: Detail[] = [];
  const add = (term: string, value: string | undefined) => {
    if (value) rows.push({ term, value });
  };
  if (node.kind === 'release') {
    const release = data.releases.find((r) => `release:${r.train.id}` === node.id);
    if (!release) return rows;
    add('Start', formatDate(release.train.startDate));
    add('End', formatDate(release.train.endDate));
    add('Description', release.train.description);
    add('Services', String(release.members.length));
    for (const m of release.milestones ?? []) {
      const state = m.reachedAt ? `reached ${formatDate(m.reachedAt)}` : 'open';
      add(`Milestone ${m.name}`, `planned ${formatDate(m.plannedDate)}, ${state}`);
    }
    return rows;
  }

  const members = new Map(data.releases.flatMap((r) => r.members.map((m) => [m.id, m])));
  if (node.kind === 'stage') {
    for (const m of members.values()) {
      const stage = m.stages.find(
        (s) =>
          `stage:${s.stageId}` === node.id && (s.state === 'released' || s.state === 'planned'),
      );
      if (stage) add(`${m.serviceName ?? ''} ${m.version}`, inStage(stage));
    }
    return rows;
  }

  const member = node.kind === 'component' ? undefined : members.get(node.versionId ?? '');
  if (!member) return rows;
  add(
    'In releases',
    data.releases
      .filter((r) => r.members.some((m) => m.id === member.id))
      .map((r) => r.train.name)
      .join(', '),
  );
  add('Release date', formatDate(member.releasedAt));
  for (const s of member.stages) add(s.stageName, inStage(s));
  return rows;
}

/** The columns of the flow graph, left to right. Empty columns are left out. */
const COLUMNS: { title: string; kinds: NodeKind[] }[] = [
  { title: 'Release trains', kinds: ['release'] },
  { title: 'Services & versions', kinds: ['service'] },
  { title: 'Stages', kinds: ['stage'] },
  { title: 'Dependencies', kinds: ['sub-service', 'component'] },
];

export const CARD = { width: 168, height: 36, gap: 8, columnGap: 84, top: 34, margin: 8, loop: 28 };

export interface Placed {
  id: string;
  column: number;
  x: number;
  y: number;
}

export interface Layout {
  width: number;
  height: number;
  columns: { title: string; count: number; x: number }[];
  nodes: Map<string, Placed>;
}

/**
 * Places the nodes in columns by kind (releases, services, stages, dependencies). The tallest column
 * sets the height, the others are spread evenly over it so the links stay short and readable.
 */
export function layoutOf(graph: Graph, available = 0): Layout {
  const columns = COLUMNS.map((c) => ({
    title: c.title,
    nodes: graph.nodes.filter((n) => c.kinds.includes(n.kind)),
  })).filter((c) => c.nodes.length > 0);
  // Releases and stages keep their order; services and dependencies are sorted by name.
  for (const c of columns) {
    if (c.title !== 'Release trains' && c.title !== 'Stages') {
      c.nodes.sort((a, b) => a.label.localeCompare(b.label));
    }
  }
  const last = columns.length - 1;
  const reserve = columns[last]?.title === 'Dependencies' ? CARD.loop : 0;
  const base =
    CARD.margin * 2 + Math.max(0, last) * (CARD.width + CARD.columnGap) + CARD.width + reserve;
  // Cards keep their size; with room to spare the gaps between the columns grow.
  const gap =
    last > 0 && available > base ? CARD.columnGap + (available - base) / last : CARD.columnGap;
  const rows = Math.max(1, ...columns.map((c) => c.nodes.length));
  const body = rows * (CARD.height + CARD.gap);
  const nodes = new Map<string, Placed>();
  columns.forEach((c, column) => {
    const x = CARD.margin + column * (CARD.width + gap);
    const slot = body / c.nodes.length;
    c.nodes.forEach((n, i) =>
      nodes.set(n.id, {
        id: n.id,
        column,
        x,
        y: CARD.top + slot * i + (slot - CARD.height) / 2,
      }),
    );
  });
  return {
    width: Math.max(base, available),
    height: CARD.top + body,
    columns: columns.map((c, i) => ({
      title: c.title,
      count: c.nodes.length,
      x: CARD.margin + i * (CARD.width + gap),
    })),
    nodes,
  };
}

/** A smooth curve from the right edge of one card to the left edge of the next column's card. */
export function curveOf(from: Placed, to: Placed): string {
  const y1 = from.y + CARD.height / 2;
  const y2 = to.y + CARD.height / 2;
  if (to.column === from.column) {
    // Inside one column (a dependency of a dependency): out of the right edge and back in.
    const x = from.x + CARD.width;
    return `M ${x} ${y1} C ${x + CARD.loop} ${y1}, ${x + CARD.loop} ${y2}, ${x} ${y2}`;
  }
  const x1 = from.x + CARD.width;
  const x2 = to.x;
  const dx = (x2 - x1) * 0.45;
  return `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`;
}

/** Shortens a card text to what fits on it. */
export function fit(text: string, max: number): string {
  return text.length <= max ? text : `${text.slice(0, max - 1)}…`;
}
