import { describe, expect, it } from 'vitest';
import type { DependencyInfo } from '../../api/dependencies-api';
import { childRow, memberRow, serviceDependencies } from './release-grid.logic';

const asDep = (value: object) => value as unknown as DependencyInfo;
const svc = (id: string, name: string, version: string, hasChildren = false) =>
  asDep({
    id: `d-${id}`,
    hasChildren,
    target: { serviceVersionId: id, serviceName: name, version },
  });
const pkg = asDep({ id: 'd-p', hasChildren: false, target: { packageId: 'p', name: 'lodash' } });

describe('release grid rows (REQ-DSH-017 to 020)', () => {
  const top = memberRow(
    { id: 'o', serviceName: 'orders', version: '2.16.0', stages: [{ stageName: 'dev' }] },
    true,
  );

  it('a top row is a member, expandable when it has service dependencies', () => {
    expect(top).toMatchObject({ key: 'o', depth: 0, path: ['o'], expandable: true, cycle: false });
  });

  it('a child row is one level deeper, with its own stages and version', () => {
    const row = childRow(svc('p', 'payments', '3.8.1', true), top, [{ stageName: 'dev' }]);
    expect(row).toMatchObject({
      key: 'o/p',
      service: 'payments',
      version: '3.8.1',
      depth: 1,
      path: ['o', 'p'],
      expandable: true,
      cycle: false,
      stages: [{ stageName: 'dev' }],
    });
  });

  it('a version on the path is a cycle: marked, no stages, not expandable', () => {
    const row = childRow(svc('o', 'orders', '2.16.0', true), top, [{ stageName: 'dev' }]);
    expect(row).toMatchObject({ cycle: true, expandable: false, stages: [] });
  });

  it('a package is no row', () => {
    expect(childRow(pkg, top, [])).toBeUndefined();
    expect(serviceDependencies([pkg, svc('p', 'payments', '1')])).toHaveLength(1);
  });
});
