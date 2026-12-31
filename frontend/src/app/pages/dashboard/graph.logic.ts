import type { DependencyInfo } from '../../api/dependencies-api';
import { serviceRefOf } from './dependency-tree.logic';

export type GraphView = 'service' | 'component';

export interface GraphNode {
  id: string;
  label: string;
  kind: 'service' | 'package';
  /** The service version selected in the table: the root of the graph. */
  selected: boolean;
}

export interface GraphEdge {
  id: string;
  source: string;
  target: string;
}

export interface GraphData {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

const MAX_DEPTH = 3;
const MAX_VERSIONS = 40;

/**
 * The direct dependencies of the root and, breadth first, of every service
 * version below it, cut at a depth and a count so the graph stays readable
 * (REQ-DSH-025). Keyed by service version ID. A failed call leaves that version
 * without dependencies; the first failure is returned, so it can be shown.
 */
export async function collectDependencies(
  list: (versionId: string) => Promise<DependencyInfo[]>,
  rootId: string,
): Promise<{ deps: Map<string, DependencyInfo[]>; failure?: unknown }> {
  let failure: unknown;
  const deps = new Map<string, DependencyInfo[]>();
  let level = [rootId];
  for (let depth = 0; depth <= MAX_DEPTH && level.length > 0; depth++) {
    const fresh = level.filter((id) => !deps.has(id)).slice(0, MAX_VERSIONS - deps.size);
    const lists = await Promise.all(
      fresh.map((id) =>
        list(id).catch((e: unknown) => {
          failure ??= e;
          return [] as DependencyInfo[];
        }),
      ),
    );
    fresh.forEach((id, i) => deps.set(id, lists[i]));
    level = [
      ...new Set(
        lists.flatMap((items) =>
          items.flatMap((d) => {
            const ref = serviceRefOf(d);
            return ref ? [ref.id] : [];
          }),
        ),
      ),
    ];
  }
  return { deps, failure };
}

/** Nodes and edges for one view. The Service view has service versions only; the Component view adds packages (REQ-DSH-025, REQ-DSH-026). */
export function buildGraph(
  root: { id: string; label: string },
  deps: Map<string, DependencyInfo[]>,
  view: GraphView,
): GraphData {
  const nodes = new Map<string, GraphNode>();
  const edges = new Map<string, GraphEdge>();
  const rootNode = `sv:${root.id}`;
  nodes.set(rootNode, { id: rootNode, label: root.label, kind: 'service', selected: true });
  for (const [ownerId, items] of deps) {
    const source = `sv:${ownerId}`;
    for (const dep of items) {
      const ref = serviceRefOf(dep);
      let target: string;
      if (ref) {
        target = `sv:${ref.id}`;
        if (!nodes.has(target)) {
          nodes.set(target, {
            id: target,
            label: `${ref.name} ${ref.version}`,
            kind: 'service',
            selected: false,
          });
        }
      } else if (view === 'component') {
        const pkg = dep.target as Record<string, unknown>;
        target = `pkg:${String(pkg['packageId'])}`;
        if (!nodes.has(target)) {
          nodes.set(target, {
            id: target,
            label: `${String(pkg['name'])} ${String(pkg['version'] ?? '')}`.trim(),
            kind: 'package',
            selected: false,
          });
        }
      } else {
        continue;
      }
      edges.set(`${source}>${target}`, { id: `${source}>${target}`, source, target });
    }
  }
  return { nodes: [...nodes.values()], edges: [...edges.values()] };
}

const COLUMN_GAP = 210;
const ROW_GAP = 70;

/**
 * Node positions, left to right. A node sits one column right of the rightmost
 * node that depends on it (an edge that closes a cycle does not count), and the
 * nodes of a column are stacked with a fixed gap around y = 0. The gaps do not
 * depend on the size of the canvas, so a small graph stays compact.
 */
export function layoutGraph(data: GraphData): Map<string, { x: number; y: number }> {
  const targets = new Map<string, string[]>(data.nodes.map((n) => [n.id, []]));
  for (const e of data.edges) targets.get(e.source)?.push(e.target);

  // Depth-first: reverse postorder is a topological order once back edges are dropped.
  const done = new Set<string>();
  const order: string[] = [];
  const visit = (id: string): void => {
    if (done.has(id) || !targets.has(id)) return;
    done.add(id);
    [...(targets.get(id) ?? [])].reverse().forEach(visit);
    order.unshift(id);
  };
  data.nodes.forEach((n) => visit(n.id));

  const rank = new Map(order.map((id, i) => [id, i]));
  const column = new Map(order.map((id) => [id, 0]));
  for (const id of order) {
    for (const target of targets.get(id) ?? []) {
      if ((rank.get(target) ?? -1) > (rank.get(id) ?? 0)) {
        column.set(target, Math.max(column.get(target) ?? 0, (column.get(id) ?? 0) + 1));
      }
    }
  }

  const columns: string[][] = [];
  for (const id of order) (columns[column.get(id) ?? 0] ??= []).push(id);
  const positions = new Map<string, { x: number; y: number }>();
  columns.forEach((ids, x) =>
    ids.forEach((id, i) =>
      positions.set(id, { x: x * COLUMN_GAP, y: (i - (ids.length - 1) / 2) * ROW_GAP }),
    ),
  );
  return positions;
}
