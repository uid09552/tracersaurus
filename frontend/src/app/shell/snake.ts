import {
  Component,
  ElementRef,
  OnDestroy,
  afterNextRender,
  computed,
  inject,
  output,
  signal,
  viewChild,
} from '@angular/core';
import { SessionService } from '../auth/session.service';
import { SIZE, best, newGame, step, turn, type Direction, type Game } from './snake.logic';

const KEYS: Record<string, Direction> = {
  ArrowUp: 'up',
  ArrowDown: 'down',
  ArrowLeft: 'left',
  ArrowRight: 'right',
  w: 'up',
  s: 'down',
  a: 'left',
  d: 'right',
};
const START_MS = 160;
const FASTEST_MS = 70;

@Component({
  selector: 'app-snake',
  template: `
    <dialog #dialog aria-labelledby="snake-title" data-testid="snake" (close)="closed.emit()">
      <header>
        <span class="lights" aria-hidden="true"><i></i><i></i><i></i></span>
        <h2 id="snake-title">Release Snake</h2>
        <button type="button" data-testid="snake-close" (click)="dialog.close()">
          [esc] Close
        </button>
      </header>
      <div class="screen">
        <p aria-hidden="true">you&#64;tracersaurus:~$ ./release-snake</p>
        <p aria-live="polite">
          versions=<strong data-testid="snake-score">{{ game().score }}</strong> best=<strong
            data-testid="snake-best"
            >{{ record() }}</strong
          >
        </p>
        <svg [attr.viewBox]="'0 0 ' + size + ' ' + size" role="img" aria-label="Game board">
          <defs>
            <pattern id="snake-grid" width="1" height="1" patternUnits="userSpaceOnUse">
              <circle class="dot" cx="0.5" cy="0.5" r="0.05" />
            </pattern>
          </defs>
          <rect [attr.width]="size" [attr.height]="size" fill="url(#snake-grid)" />
          @for (c of game().snake; track $index; let head = $first) {
            <rect
              [class.head]="head"
              class="snake"
              [attr.x]="c.x + 0.08"
              [attr.y]="c.y + 0.08"
              width="0.84"
              height="0.84"
              rx="0.1"
            />
          }
          <text class="food" [attr.x]="game().food.x + 0.5" [attr.y]="game().food.y + 0.8">v</text>
          @for (b of game().bugs; track $index) {
            <text class="bug" [attr.x]="b.x + 0.5" [attr.y]="b.y + 0.82">✱</text>
          }
        </svg>
        <p data-testid="snake-status">
          &gt;
          @if (game().over) {
            segfault: A bug got you. Press Space to play again.
          } @else if (!running()) {
            Eat the versions v, avoid the bugs ✱. Start with an arrow key.
          } @else {
            running… arrow keys or W A S D.
          }
          <span class="cursor" aria-hidden="true">█</span>
        </p>
      </div>
      <div class="pad">
        @for (d of directions; track d[0]) {
          <button type="button" [attr.aria-label]="d[0]" (click)="steer(d[0])">{{ d[1] }}</button>
        }
        <button type="button" data-testid="snake-again" (click)="restart()">New game</button>
      </div>
    </dialog>
  `,
  // A terminal is dark whatever the theme of the app is: it has its own colours.
  styles: `
    dialog {
      --term-bg: #06100a;
      --term-bar: #101c14;
      --term-fg: #3dff7f;
      --term-dim: #1f7a43;
      --term-bug: #ff5c57;
      --term-food: #ffd75f;
      width: min(30rem, calc(100vw - 2rem));
      padding: 0;
      background: var(--term-bg);
      color: var(--term-fg);
      border: 1px solid var(--term-dim);
      border-radius: 0.5rem;
      box-shadow: 0 0 2rem rgb(61 255 127 / 25%);
      font-family: ui-monospace, 'Cascadia Code', Menlo, Consolas, monospace;
      text-shadow: 0 0 0.35rem rgb(61 255 127 / 60%);
    }
    dialog::backdrop {
      background: rgb(0 0 0 / 75%);
    }
    header {
      display: flex;
      align-items: center;
      gap: 0.75rem;
      padding: 0.5rem 0.75rem;
      background: var(--term-bar);
      border-bottom: 1px solid var(--term-dim);
    }
    .lights i {
      display: inline-block;
      width: 0.7rem;
      height: 0.7rem;
      margin-right: 0.3rem;
      border-radius: 50%;
      background: var(--term-bug);
    }
    .lights i:nth-child(2) {
      background: var(--term-food);
    }
    .lights i:nth-child(3) {
      background: var(--term-fg);
    }
    dialog header h2 {
      flex: 1;
      margin: 0;
      font: inherit;
      font-weight: 700;
      color: var(--term-fg);
    }
    .screen {
      position: relative;
      padding: 0.25rem 0.75rem;
    }
    /* Scanlines over the whole screen. */
    .screen::after {
      content: '';
      position: absolute;
      inset: 0;
      pointer-events: none;
      background: repeating-linear-gradient(transparent 0 2px, rgb(0 0 0 / 30%) 2px 4px);
    }
    p {
      margin: 0.5rem 0;
    }
    svg {
      display: block;
      width: 100%;
      border: 1px dashed var(--term-dim);
    }
    .dot {
      fill: var(--term-dim);
    }
    .snake {
      fill: var(--term-fg);
      opacity: 0.75;
      filter: drop-shadow(0 0 0.15px var(--term-fg));
    }
    .snake.head {
      opacity: 1;
    }
    .food,
    .bug {
      font-size: 1.1px;
      font-weight: 700;
      text-anchor: middle;
    }
    .food {
      fill: var(--term-food);
    }
    .bug {
      fill: var(--term-bug);
    }
    .cursor {
      animation: blink 1s steps(1) infinite;
    }
    @keyframes blink {
      50% {
        opacity: 0;
      }
    }
    @media (prefers-reduced-motion: reduce) {
      .cursor {
        animation: none;
      }
    }
    .pad {
      display: flex;
      gap: 0.5rem;
      flex-wrap: wrap;
      padding: 0 0.75rem 0.75rem;
    }
    button {
      padding: 0.25rem 0.75rem;
      border: 1px solid var(--term-dim);
      border-radius: 0.25rem;
      background: none;
      color: inherit;
      font: inherit;
      text-shadow: inherit;
      cursor: pointer;
    }
    button:hover,
    button:focus-visible {
      background: var(--term-fg);
      color: var(--term-bg);
      text-shadow: none;
    }
  `,
  host: { '(document:keydown)': 'key($event)' },
})
export class Snake implements OnDestroy {
  readonly closed = output<void>();
  private readonly session = inject(SessionService);
  private readonly dialog = viewChild.required<ElementRef<HTMLDialogElement>>('dialog');

  protected readonly size = SIZE;
  protected readonly directions: [Direction, string][] = [
    ['left', '←'],
    ['up', '↑'],
    ['down', '↓'],
    ['right', '→'],
  ];
  protected readonly game = signal<Game>(newGame());
  protected readonly running = signal(false);
  private readonly user = computed(() => this.session.me()?.subject ?? 'anonymous');
  protected readonly record = signal(best(localStorage, this.user(), 0));
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    afterNextRender(() => this.dialog().nativeElement.showModal());
  }

  ngOnDestroy(): void {
    clearTimeout(this.timer);
  }

  protected key(event: KeyboardEvent): void {
    const to = KEYS[event.key];
    if (to) {
      event.preventDefault();
      this.steer(to);
    } else if (event.key === ' ' && this.game().over) {
      event.preventDefault();
      this.restart();
    }
  }

  protected steer(to: Direction): void {
    if (this.game().over) return;
    this.game.update((g) => turn(g, to));
    if (!this.running()) {
      this.running.set(true);
      this.tick();
    }
  }

  protected restart(): void {
    clearTimeout(this.timer);
    this.running.set(false);
    this.game.set(newGame());
  }

  private tick(): void {
    const wait = Math.max(FASTEST_MS, START_MS - this.game().score * 4);
    this.timer = setTimeout(() => {
      this.game.update((g) => step(g));
      this.record.set(best(localStorage, this.user(), this.game().score));
      if (this.game().over) this.running.set(false);
      else this.tick();
    }, wait);
  }
}
