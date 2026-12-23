import { describe, expect, it } from 'vitest';
import { SIZE, best, newGame, step, turn, type Game } from './snake.logic';

/** Always the first free cell. */
const first = () => 0;
const game = (over: Partial<Game> = {}): Game => ({
  ...newGame(first),
  snake: [
    { x: 5, y: 5 },
    { x: 4, y: 5 },
    { x: 3, y: 5 },
  ],
  food: { x: 0, y: 0 },
  ...over,
});

describe('release snake (REQ-NAV-006)', () => {
  it('moves one cell in its direction', () => {
    const next = step(game(), first);
    expect(next.snake).toEqual([
      { x: 6, y: 5 },
      { x: 5, y: 5 },
      { x: 4, y: 5 },
    ]);
  });

  it('grows and scores when it eats a version, and every third one brings a bug', () => {
    let next = step(game({ food: { x: 6, y: 5 } }), first);
    expect([next.score, next.snake.length, next.bugs.length]).toEqual([1, 4, 0]);
    expect(next.food).not.toEqual({ x: 6, y: 5 });
    next = step(game({ food: { x: 6, y: 5 }, score: 2 }), first);
    expect(next.bugs).toHaveLength(1);
  });

  it('does not turn back into itself', () => {
    expect(turn(game(), 'left').next).toBe('right');
    expect(turn(game(), 'up').next).toBe('up');
    // Two quick turns must not add up to a reversal within one step.
    expect(turn(turn(game(), 'up'), 'left').next).toBe('up');
  });

  it('ends at a wall, at a bug and at its own body', () => {
    const at = (x: number) => [{ x, y: 5 }];
    expect(step(game({ snake: at(SIZE - 1) }), first).over).toBe(true);
    expect(step(game({ bugs: [{ x: 6, y: 5 }] }), first).over).toBe(true);
    const curled = [
      { x: 5, y: 5 },
      { x: 5, y: 6 },
      { x: 6, y: 6 },
      { x: 6, y: 5 },
      { x: 7, y: 5 },
    ];
    expect(step(game({ snake: curled }), first).over).toBe(true);
  });

  it('keeps the best score of each user', () => {
    const data = new Map<string, string>();
    const store = {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
    };
    expect(best(store, 'ada', 4)).toBe(4);
    expect(best(store, 'ada', 2)).toBe(4);
    expect(best(store, 'bob', 0)).toBe(0);
  });
});
