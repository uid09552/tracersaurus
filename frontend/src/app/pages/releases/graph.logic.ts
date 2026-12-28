import type { LinkState, ReleaseLink } from '../../api/generated/types.gen';
import { CARD, curveOf } from '../explore/explore.logic';
import { originLabel } from './release.logic';

/** Three columns: upstream, the chosen release, downstream (REQ-REL-009). */
export const GRAPH = {
  card: { width: 250, height: 112 },
  /** The middle card grows with its stages; lines end within `spread` of its centre. */
  middle: { width: 360, spread: 120 },
  gap: 180,
  rowGap: 20,
  top: 36,
  minHeight: 340,
};

export type Side = 'upstream' | 'downstream';

export interface GraphCard {
  side: Side;
  link: ReleaseLink;
  x: number;
  y: number;
}

export interface GraphEdge {
  d: string;
  state?: LinkState;
  origin: string;
  endY: number;
  labelX: number;
  labelY: number;
}

export interface GraphLayout {
  width: number;
  height: number;
  cards: GraphCard[];
  edges: GraphEdge[];
  center: { x: number; y: number };
}

/** The curve of the explore graph between two points: it wants two cards of its own size. */
const curve = (x1: number, y1: number, x2: number, y2: number) =>
  curveOf(
    { id: '', column: 0, x: x1 - CARD.width, y: y1 - CARD.height / 2 },
    { id: '', column: 1, x: x2, y: y2 - CARD.height / 2 },
  );

export function graphLayout(
  upstream: readonly ReleaseLink[],
  downstream: readonly ReleaseLink[],
  tall = GRAPH.card.height,
): GraphLayout {
  const { card, middle, gap, rowGap, top, minHeight } = GRAPH;
  const row = tall + rowGap;
  const column = (n: number) => n * row - rowGap;
  const height = Math.max(minHeight, top + column(Math.max(upstream.length, downstream.length)));
  const center = { x: card.width + gap, y: (top + height) / 2 };
  const right = center.x + middle.width + gap;
  const cards: GraphCard[] = [];
  const edges: GraphEdge[] = [];
  const place = (side: Side, links: readonly ReleaseLink[]) => {
    const first = center.y - column(links.length) / 2;
    const step = Math.min(44, middle.spread / Math.max(links.length - 1, 1));
    links.forEach((link, i) => {
      const x = side === 'upstream' ? 0 : right;
      const y = first + i * row;
      cards.push({ side, link, x, y });
      const endY = center.y + (i - (links.length - 1) / 2) * step;
      const cardY = y + tall / 2;
      const [x1, y1, x2, y2] =
        side === 'upstream'
          ? [card.width, cardY, center.x, endY]
          : [center.x + middle.width, endY, right, cardY];
      edges.push({
        d: curve(x1, y1, x2, y2),
        state: link.state,
        origin: originLabel(link.sources),
        endY,
        labelX: (x1 + x2) / 2,
        labelY: (y1 + y2) / 2,
      });
    });
  };
  place('upstream', upstream);
  place('downstream', downstream);
  return { width: right + card.width, height, cards, edges, center };
}

const MIN = 50;
const MAX = 200;
const clamp = (zoom: number) => Math.min(MAX, Math.max(MIN, zoom));

export function stepZoom(zoom: number, direction: 1 | -1): number {
  return clamp(zoom + direction * 10);
}

/** The zoom at which the graph fills the width; never larger than its own size. */
export function fitZoom(available: number, width: number): number {
  return clamp(Math.min(100, Math.floor((available / width) * 100)));
}

/** A generous estimate: characters on a line of a card, and the height of that line. */
const NAME_CHARS = 24;
const TEXT_CHARS = 28;
const LINE = 20;
/** The state badge, the padding and the border. */
const AROUND = 48;

/** The height of all cards, so that the longest wrapped text fits (REQ-REL-009). */
export function cardHeight(
  texts: readonly { name: string; version: string; detail: string }[],
): number {
  const lines = (text: string, chars: number) => Math.ceil(text.length / chars);
  return Math.max(
    GRAPH.card.height,
    ...texts.map(
      (t) =>
        AROUND +
        LINE *
          (lines(t.name, NAME_CHARS) + lines(t.version, TEXT_CHARS) + lines(t.detail, TEXT_CHARS)),
    ),
  );
}
