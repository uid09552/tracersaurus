import { describe, expect, it } from 'vitest';
import type { DependencyInfo } from '../../api/dependencies-api';
import { buildGraph, collectDependencies, layoutGraph } from './graph.logic';

const asDep = (value: object) => value as unknown as DependencyInfo;
const svc = (id: string, name: string, version: string) =>
  asDep({
    id: `d-${id}`,
    source: 'manual',
    target: { serviceVersionId: id, serviceName: name, version },
  });
const pkg = (id: string, name: string, version: string) =>
  asDep({ id: `d-${id}`, source: 'sbom', target: { packageId: id, name, version } });

const data: Record<string, DependencyInfo[]> = {
  orders: [
    svc('payments', 'payments', '3.8.1'),
    svc('iam', 'iam', '1.0.0'),
    pkg('lodash', 'lodash', '4.17.21'),
  ],
  payments: [svc('iam', 'iam', '1.0.0')],
  iam: [],
};

describe('collectDependencies (REQ-DSH-025)', () => {
  it('lists the root and every service version below it once', async () => {
    const calls: string[] = [];
    const { deps, failure } = await collectDependencies(async (id) => {
      calls.push(id);
      return data[id] ?? [];
    }, 'orders');
    expect([...deps.keys()].sort()).toEqual(['iam', 'orders', 'payments']);
    expect(calls.filter((c) => c === 'iam')).toHaveLength(1);
    expect(failure).toBeUndefined();
  });

  it('survives a failing call and ends on a cycle', async () => {
    const cyc: Record<string, DependencyInfo[]> = {
      a: [svc('b', 'b', '1')],
      b: [svc('a', 'a', '1')],
    };
    const { deps, failure } = await collectDependencies(async (id) => {
      if (id === 'b') throw new Error('boom');
      return cyc[id] ?? [];
    }, 'a');
    expect([...deps.keys()].sort()).toEqual(['a', 'b']);
    expect(failure).toEqual(new Error('boom'));
  });
});

describe('buildGraph (REQ-DSH-025, REQ-DSH-026)', () => {
  const deps = new Map(Object.entries(data));
  const root = { id: 'orders', label: 'orders 2.16.0' };

  it('Service view: service versions only, the root marked selected', () => {
    const g = buildGraph(root, deps, 'service');
    expect(g.nodes.map((n) => n.label).sort()).toEqual([
      'iam 1.0.0',
      'orders 2.16.0',
      'payments 3.8.1',
    ]);
    expect(g.edges.map((e) => e.id).sort()).toEqual([
      'sv:orders>sv:iam',
      'sv:orders>sv:payments',
      'sv:payments>sv:iam',
    ]);
    expect(g.nodes.filter((n) => n.selected).map((n) => n.label)).toEqual(['orders 2.16.0']);
  });

  it('Component view adds the package nodes', () => {
    const g = buildGraph(root, deps, 'component');
    expect(g.nodes.map((n) => n.label)).toContain('lodash 4.17.21');
    expect(g.edges.map((e) => e.id)).toContain('sv:orders>pkg:lodash');
  });
});

describe('layoutGraph', () => {
  const graph = (ids: string[], edges: [string, string][]) => ({
    nodes: ids.map((id) => ({ id, label: id, kind: 'service' as const, selected: false })),
    edges: edges.map(([source, target]) => ({ id: `${source}>${target}`, source, target })),
  });
  const at = (g: ReturnType<typeof graph>) => Object.fromEntries(layoutGraph(g));

  it('puts a chain in one row, one column per step', () => {
    const p = at(
      graph(
        ['a', 'b', 'c'],
        [
          ['a', 'b'],
          ['b', 'c'],
        ],
      ),
    );
    expect([p['a'].y, p['b'].y, p['c'].y]).toEqual([0, 0, 0]);
    expect(p['b'].x - p['a'].x).toBe(p['c'].x - p['b'].x);
    expect(p['b'].x).toBeGreaterThan(p['a'].x);
  });

  it('stacks siblings with a small fixed gap, centered on the root', () => {
    const p = at(
      graph(
        ['a', 'b', 'c', 'd'],
        [
          ['a', 'b'],
          ['a', 'c'],
          ['a', 'd'],
        ],
      ),
    );
    expect(p['a'].y).toBe(0);
    expect([p['b'].y, p['c'].y, p['d'].y]).toEqual([-70, 0, 70]);
  });

  it('puts a dependency right of every node that uses it', () => {
    const p = at(
      graph(
        ['a', 'b', 'c'],
        [
          ['a', 'b'],
          ['a', 'c'],
          ['b', 'c'],
        ],
      ),
    );
    expect(p['c'].x).toBeGreaterThan(p['b'].x);
  });

  it('terminates on a cycle and places every node', () => {
    const p = at(
      graph(
        ['a', 'b'],
        [
          ['a', 'b'],
          ['b', 'a'],
        ],
      ),
    );
    expect(Object.keys(p).sort()).toEqual(['a', 'b']);
  });
});
