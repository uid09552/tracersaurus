import { describe, expect, it } from 'vitest';
import { GRAPH, cardHeight, fitZoom, graphLayout, stepZoom } from './graph.logic';

const link = (id: string, state?: 'ready' | 'atRisk') => ({
  serviceVersion: {
    kind: 'serviceVersion' as const,
    serviceVersionId: id,
    serviceId: 's',
    serviceName: id,
    projectId: 'p',
    version: '1',
  },
  projectName: 'shop',
  sources: ['manual' as const],
  state,
});

/** REQ-REL-009: upstream on the left, the release in the middle, downstream on the right. */
describe('graphLayout', () => {
  const layout = graphLayout([link('a', 'atRisk'), link('b', 'ready')], [link('c')]);

  it('puts the three columns side by side without overlap', () => {
    const [a, b, c] = layout.cards;
    expect([a.side, b.side, c.side]).toEqual(['upstream', 'upstream', 'downstream']);
    expect(a.x + GRAPH.card.width).toBeLessThan(layout.center.x);
    expect(layout.center.x + GRAPH.middle.width).toBeLessThan(c.x);
    expect(b.y - a.y).toBeGreaterThanOrEqual(GRAPH.card.height);
    expect(layout.width).toBe(c.x + GRAPH.card.width);
    expect(layout.height).toBeGreaterThanOrEqual(b.y + GRAPH.card.height);
  });

  it('draws one curve per link, towards the release that depends', () => {
    expect(layout.edges.length).toBe(3);
    const [a, , c] = layout.edges;
    expect(a.d).toMatch(/^M 250 /);
    expect(a.d.endsWith(`${layout.center.x} ${a.endY}`)).toBe(true);
    expect(c.d).toMatch(new RegExp(`^M ${layout.center.x + GRAPH.middle.width} `));
    expect(a.state).toBe('atRisk');
    expect(c.state).toBeUndefined();
    expect(a.origin).toBe('Manual');
    expect(a.labelX).toBeGreaterThan(GRAPH.card.width);
    expect(a.labelX).toBeLessThan(layout.center.x);
  });

  it('keeps the ends inside the middle card however many links there are', () => {
    const many = graphLayout(
      Array.from({ length: 100 }, (_, i) => link(`u${i}`)),
      [],
    );
    for (const edge of many.edges) {
      expect(Math.abs(edge.endY - many.center.y)).toBeLessThanOrEqual(GRAPH.middle.spread / 2);
    }
    expect(many.height).toBeGreaterThan(100 * GRAPH.card.height);
  });

  it('has room for the middle card without links', () => {
    expect(graphLayout([], []).height).toBeGreaterThanOrEqual(GRAPH.minHeight);
  });
});

describe('zoom', () => {
  it('steps by 10 % between 50 and 200 %', () => {
    expect(stepZoom(100, 1)).toBe(110);
    expect(stepZoom(200, 1)).toBe(200);
    expect(stepZoom(50, -1)).toBe(50);
    expect(stepZoom(73, -1)).toBe(63);
  });

  it('fits the width, within the same limits', () => {
    expect(fitZoom(600, 1200)).toBe(50);
    expect(fitZoom(900, 1200)).toBe(75);
    expect(fitZoom(5000, 1200)).toBe(100);
    expect(fitZoom(100, 1200)).toBe(50);
  });
});

/** The cards wrap their text, so the layout needs their height (REQ-REL-009). */
describe('cardHeight', () => {
  const short = { name: 'auth', version: '2.8.0 · platform', detail: 'ready for prod' };

  it('keeps the usual height for short texts', () => {
    expect(cardHeight([])).toBe(GRAPH.card.height);
    expect(cardHeight([short])).toBe(GRAPH.card.height);
  });

  it('grows every card with the longest one', () => {
    const long = {
      name: 'customer-notification-preferences-service',
      version: '12.14.3 · platform',
      detail:
        'waits for customer-notification-preferences-service 12.14.3: prod planned 08-01-2027',
    };
    const height = cardHeight([short, long]);
    expect(height).toBeGreaterThanOrEqual(cardHeight([short]) + 3 * 18);
  });

  it('is what the layout places the cards with', () => {
    const link = {
      serviceVersion: { serviceVersionId: 'a' },
      sources: ['manual'],
    } as unknown as Parameters<typeof graphLayout>[0][number];
    const layout = graphLayout([link, link], [], 200);
    expect(layout.cards[1].y - layout.cards[0].y).toBe(200 + GRAPH.rowGap);
  });
});
