import type { DependencyInfo } from '../../api/dependencies-api';
import { serviceRefOf } from './dependency-tree.logic';
import type { StageLike } from './timeline.logic';

/** One row of the release table: a service version, at some depth of the dependency tree (REQ-DSH-017 to 020). */
export interface GridRow {
  /** Unique: the same service version can be a dependency of two rows. */
  key: string;
  /** The service version ID. */
  id: string;
  service: string;
  /** The service's ID, when known: the row menu opens the service page. */
  serviceId?: string;
  version: string;
  depth: number;
  /** Service version IDs from the top row to this one, this one included. */
  path: string[];
  expandable: boolean;
  expanded: boolean;
  /** Already on the path to the top: shown as "already shown", never expanded. */
  cycle: boolean;
  stages: StageLike[];
}

/** A top row: a member of the train. */
export function memberRow(
  m: { id: string; serviceId?: string; serviceName?: string; version: string; stages: StageLike[] },
  expandable: boolean,
): GridRow {
  return {
    key: m.id,
    id: m.id,
    service: m.serviceName ?? '',
    serviceId: m.serviceId,
    version: m.version,
    depth: 0,
    path: [m.id],
    expandable,
    expanded: false,
    cycle: false,
    stages: m.stages,
  };
}

/** The row for a dependency below `parent`, or undefined for a package (packages are not rows). `stages` come from the dependency's own service version. */
export function childRow(
  dep: DependencyInfo,
  parent: GridRow,
  stages: StageLike[],
): GridRow | undefined {
  const ref = serviceRefOf(dep);
  if (!ref) return undefined;
  const cycle = parent.path.includes(ref.id);
  return {
    key: `${parent.key}/${ref.id}`,
    id: ref.id,
    service: ref.name,
    serviceId: ref.serviceId,
    version: ref.version,
    depth: parent.depth + 1,
    path: [...parent.path, ref.id],
    expandable: dep.hasChildren === true && !cycle,
    expanded: false,
    cycle,
    stages: cycle ? [] : stages,
  };
}

/** The dependencies that are service versions. */
export function serviceDependencies(deps: DependencyInfo[]): DependencyInfo[] {
  return deps.filter((d) => serviceRefOf(d) !== undefined);
}
