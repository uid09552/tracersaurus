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
 * (REQ-DSH-025). Keyed by service version ID. A failed call counts as none.
 */
export async function collectDependencies(
  list: (versionId: string) => Promise<DependencyInfo[]>,
  rootId: string,
): Promise<Map<string, DependencyInfo[]>> {
  const deps = new Map<string, DependencyInfo[]>();
  let level = [rootId];
  for (let depth = 0; depth <= MAX_DEPTH && level.length > 0; depth++) {
    const fresh = level.filter((id) => !deps.has(id)).slice(0, MAX_VERSIONS - deps.size);
    const lists = await Promise.all(
      fresh.map((id) => list(id).catch(() => [] as DependencyInfo[])),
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
  return deps;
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
