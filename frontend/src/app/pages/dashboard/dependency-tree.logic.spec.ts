import { describe, expect, it } from 'vitest';
import type { DependencyInfo } from '../../api/dependencies-api';
import { collapse, insertChildren, nodeFrom, type TreeNode } from './dependency-tree.logic';

/**
 * Fixtures with the fields the tree reads. The generated `Dependency` type
 * intersects two different `kind` literals for the target, so no object
 * satisfies it; the cast is the fixture's, not the code's.
 */
const asDep = (value: object) => value as unknown as DependencyInfo;

const service = (id: string, name: string, version: string, hasChildren = false) =>
  asDep({
    id: `dep-${id}`,
    serviceVersionId: 'root',
    source: 'manual' as const,
    hasChildren,
    target: {
      kind: 'serviceVersion' as const,
      serviceVersionId: id,
      serviceId: `svc-${name}`,
      serviceName: name,
      projectId: 'p',
      version,
    },
  });
const pkg = (id: string, name: string, version: string, hasChildren = false) =>
  asDep({
    id: `dep-${id}`,
    serviceVersionId: 'root',
    source: 'sbom' as const,
    hasChildren,
    target: {
      kind: 'package' as const,
      packageId: id,
      key: `pkg:npm/${name}@${version}`,
      purlMissing: false,
      name,
      version,
    },
  });

describe('nodeFrom (REQ-DSH-009, REQ-DSH-010)', () => {
  it('labels a service version node with name and version, and keeps its origin', () => {
    const node = nodeFrom(service('v1', 'payments', '3.8.1', true), 'root', ['root'], 1);
    expect(node).toMatchObject({
      label: 'payments 3.8.1',
      origin: 'manual',
      kind: 'service',
      refId: 'v1',
      ownerVersionId: 'root',
      depth: 1,
      expandable: true,
      cycle: false,
    });
    expect(node.path).toEqual(['root', 'v1']);
  });

  it('labels a package node with name and version, owned by the version that listed it', () => {
    const node = nodeFrom(pkg('p1', 'lodash', '4.17.21'), 'v9', ['root', 'v9'], 2);
    expect(node).toMatchObject({
      label: 'lodash 4.17.21',
      origin: 'sbom',
      kind: 'package',
      refId: 'p1',
      ownerVersionId: 'v9',
      expandable: false,
    });
  });

  it('has no expand control without children', () => {
    expect(nodeFrom(service('v1', 'iam', '1.0.0', false), 'root', ['root'], 1).expandable).toBe(
      false,
    );
  });
});

describe('cycles (REQ-DSH-011)', () => {
  it('marks a service version already on the path and does not let it expand', () => {
    const node = nodeFrom(service('root', 'orders', '2.16.0', true), 'v1', ['root', 'v1'], 2);
    expect(node.cycle).toBe(true);
    expect(node.expandable).toBe(false);
  });
});

describe('insertChildren and collapse (REQ-DSH-010)', () => {
  const root: TreeNode = nodeFrom(service('r', 'orders', '2.16.0', true), 'x', [], 0);
  const a = nodeFrom(service('a', 'payments', '3.8.1', true), 'r', ['r'], 1);
  const b = nodeFrom(pkg('b', 'lodash', '4.17.21'), 'r', ['r'], 1);
  const c = nodeFrom(service('c', 'iam', '1.0.0'), 'a', ['r', 'a'], 2);

  it('inserts the children right below their parent', () => {
    const list = insertChildren([root, a, b], a.key, [c]);
    expect(list.map((n) => n.label)).toEqual([
      'orders 2.16.0',
      'payments 3.8.1',
      'iam 1.0.0',
      'lodash 4.17.21',
    ]);
    expect(list[1].expanded).toBe(true);
  });

  it('collapses a node by removing all its descendants', () => {
    const open = insertChildren([root, a, b], a.key, [c]);
    const closed = collapse(open, a.key);
    expect(closed.map((n) => n.label)).toEqual([
      'orders 2.16.0',
      'payments 3.8.1',
      'lodash 4.17.21',
    ]);
    expect(closed[1].expanded).toBe(false);
  });
});
