/** Release Snake, the easter egg (REQ-NAV-006): the rules, without the screen. */

export const SIZE = 17;

export type Direction = 'up' | 'down' | 'left' | 'right';

export interface Cell {
  x: number;
  y: number;
}

export interface Game {
  /** Head first. */
  snake: readonly Cell[];
  /** The direction of the last step. */
  dir: Direction;
  /** The direction of the next step. */
  next: Direction;
  /** The version to eat. */
  food: Cell;
  bugs: readonly Cell[];
  score: number;
  over: boolean;
}

const MOVES: Record<Direction, Cell> = {
  up: { x: 0, y: -1 },
  down: { x: 0, y: 1 },
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
};
const BACK: Record<Direction, Direction> = {
  up: 'down',
  down: 'up',
  left: 'right',
  right: 'left',
};
/** Every so many versions a bug appears. */
const BUG_EVERY = 3;

const same = (a: Cell, b: Cell) => a.x === b.x && a.y === b.y;

/** A free cell; `taken` never fills the board in a game anyone can play. */
function free(taken: readonly Cell[], random: () => number): Cell {
  const cells: Cell[] = [];
  for (let y = 0; y < SIZE; y++) {
    for (let x = 0; x < SIZE; x++) {
      if (!taken.some((t) => t.x === x && t.y === y)) cells.push({ x, y });
    }
  }
  return cells[Math.floor(random() * cells.length)] ?? { x: 0, y: 0 };
}

export function newGame(random: () => number = Math.random): Game {
  const middle = Math.floor(SIZE / 2);
  const snake = [2, 1, 0].map((i) => ({ x: middle - 2 + i, y: middle }));
  return {
    snake,
    dir: 'right',
    next: 'right',
    food: free(snake, random),
    bugs: [],
    score: 0,
    over: false,
  };
}

export function turn(game: Game, to: Direction): Game {
  return to === BACK[game.dir] ? game : { ...game, next: to };
}

export function step(game: Game, random: () => number = Math.random): Game {
  if (game.over) return game;
  const head = { x: game.snake[0].x + MOVES[game.next].x, y: game.snake[0].y + MOVES[game.next].y };
  const eats = same(head, game.food);
  // The tail leaves its cell in the same step, unless the snake grows.
  const body = eats ? game.snake : game.snake.slice(0, -1);
  const outside = head.x < 0 || head.y < 0 || head.x >= SIZE || head.y >= SIZE;
  if (outside || [...body, ...game.bugs].some((c) => same(c, head))) return { ...game, over: true };
  const snake = [head, ...body];
  if (!eats) return { ...game, snake, dir: game.next };
  const score = game.score + 1;
  const bugs =
    score % BUG_EVERY === 0 ? [...game.bugs, free([...snake, ...game.bugs], random)] : game.bugs;
  return { ...game, snake, dir: game.next, score, bugs, food: free([...snake, ...bugs], random) };
}

type Store = Pick<Storage, 'getItem' | 'setItem'>;

/** The best score of `user` in this browser, after counting `score`. */
export function best(store: Store, user: string, score: number): number {
  const key = `tracersaurus.snake.${user}`;
  try {
    const stored = Number(store.getItem(key)) || 0;
    if (score <= stored) return stored;
    store.setItem(key, String(score));
  } catch {
    // Storage can be blocked; the score then counts for this game only.
  }
  return score;
}
