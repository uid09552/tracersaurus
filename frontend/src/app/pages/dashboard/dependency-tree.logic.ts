import type { DependencyInfo } from '../../api/dependencies-api';

/** One line of the dependency tree, in display order (REQ-DSH-009 to 011). */
export interface TreeNode {
  /** Unique in the tree: the same package can appear under two parents. */
  key: string;
  label: string;
  /** Absent on the root, which is the selected version itself. */
  origin?: 'manual' | 'sbom';
  kind: 'service' | 'package';
  /** The service version ID or the package ID. */
  refId: string;
  /** The service version whose `listDependencies` answer contained this node. A package expands in that context. */
  ownerVersionId: string;
  depth: number;
  /** Service version IDs from the root to this node, this node included when it is a service version. */
  path: string[];
  /** Has dependencies and is not a repeat: shows an expand control. */
  expandable: boolean;
  /** A service version already on the path to the root: shown as "already shown". */
  cycle: boolean;
  expanded: boolean;
  /** A package that cross-product resolution linked to a service version (REQ-DEP-007): shown and expanded as that version. */
  resolved: boolean;
  /** A first-party package that matches no single service version (REQ-DEP-007). */
  unresolved: boolean;
}

/**
 * A tree node for a dependency. `ancestors` are the service version IDs on
 * the path above it, the root included.
 */
export function nodeFrom(
  dep: DependencyInfo,
  ownerVersionId: string,
  ancestors: string[],
  depth: number,
  parentKey = '',
): TreeNode {
  const target = dep.target as Record<string, unknown>;
  const resolvedId = resolvedVersionOf(target);
  const isService = 'serviceVersionId' in target || resolvedId !== undefined;
  const refId = String(
    resolvedId ?? (isService ? target['serviceVersionId'] : target['packageId']),
  );
  const label =
    isService && resolvedId === undefined
      ? `${String(target['serviceName'])} ${String(target['version'])}`
      : `${String(target['name'])} ${String(target['version'] ?? '')}`.trim();
  const cycle = isService && ancestors.includes(refId);
  return {
    key: `${parentKey}/${dep.id}`,
    label,
    origin: dep.source,
    kind: isService ? 'service' : 'package',
    refId,
    ownerVersionId,
    depth,
    path: isService ? [...ancestors, refId] : ancestors,
    expandable: dep.hasChildren === true && !cycle,
    cycle,
    expanded: false,
    resolved: resolvedId !== undefined,
    unresolved: !isService && target['unresolved'] === true,
  };
}

/** The service version a package was resolved to, if any (REQ-DEP-007). */
function resolvedVersionOf(target: Record<string, unknown>): string | undefined {
  const id = target['resolvedServiceVersionId'];
  return typeof id === 'string' && id !== '' ? id : undefined;
}

/** Shows `children` right below the node with `key` and marks it expanded. */
export function insertChildren<T extends Row>(nodes: T[], key: string, children: T[]): T[] {
  const at = nodes.findIndex((n) => n.key === key);
  if (at < 0) return nodes;
  return [
    ...nodes.slice(0, at),
    { ...nodes[at], expanded: true },
    ...children,
    ...nodes.slice(at + 1),
  ];
}

/** Hides everything below the node with `key` and marks it collapsed. */
export function collapse<T extends Row>(nodes: T[], key: string): T[] {
  const at = nodes.findIndex((n) => n.key === key);
  if (at < 0) return nodes;
  const depth = nodes[at].depth;
  let end = at + 1;
  while (end < nodes.length && nodes[end].depth > depth) end++;
  return [...nodes.slice(0, at), { ...nodes[at], expanded: false }, ...nodes.slice(end)];
}

/** What `insertChildren` and `collapse` need of a row: tree and grid rows both have it. */
interface Row {
  key: string;
  depth: number;
  expanded: boolean;
}

/** The service version a dependency points to, or undefined for a package. */
export function serviceRefOf(
  dep: DependencyInfo,
): { id: string; name: string; version: string; serviceId?: string } | undefined {
  const target = dep.target as Record<string, unknown>;
  const resolvedId = resolvedVersionOf(target);
  if (resolvedId !== undefined) {
    return {
      id: resolvedId,
      name: String(target['name']),
      version: String(target['version'] ?? ''),
    };
  }
  if (!('serviceVersionId' in target)) return undefined;
  return {
    id: String(target['serviceVersionId']),
    name: String(target['serviceName']),
    version: String(target['version']),
    serviceId: target['serviceId'] === undefined ? undefined : String(target['serviceId']),
  };
}
