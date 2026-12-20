import {
  Component,
  ElementRef,
  InjectionToken,
  OnDestroy,
  effect,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import type { BoardEntry, BoardHandle } from '../cloudscape/board-view';

export type { BoardEntry };

/** Loads and mounts the Cloudscape board. A token so tests can replace the React tree. */
export const MOUNT_BOARD = new InjectionToken<(host: HTMLElement) => Promise<BoardHandle>>(
  'MOUNT_BOARD',
  {
    providedIn: 'root',
    factory: () => async (host) => (await import('../cloudscape/board-view')).mountBoard(host),
  },
);

function load(key: string | undefined, defaults: readonly BoardEntry[]): BoardEntry[] {
  if (!key) return [...defaults];
  try {
    const saved = JSON.parse(localStorage.getItem(key) ?? 'null') as BoardEntry[] | null;
    if (!Array.isArray(saved)) return [...defaults];
    const known = new Map(defaults.map((d) => [d.id, d]));
    const kept = saved
      .filter((s) => known.has(s.id))
      .map((s) => ({ ...known.get(s.id)!, columnSpan: s.columnSpan, rowSpan: s.rowSpan }));
    const missing = defaults.filter((d) => !kept.some((k) => k.id === d.id));
    return [...kept, ...missing];
  } catch {
    return [...defaults]; // Storage can be blocked or hold something else: use the default layout.
  }
}

function save(key: string | undefined, entries: readonly BoardEntry[]): void {
  if (!key) return;
  try {
    localStorage.setItem(
      key,
      JSON.stringify(entries.map(({ id, columnSpan, rowSpan }) => ({ id, columnSpan, rowSpan }))),
    );
  } catch {
    // See load().
  }
}

/**
 * A Cloudscape board (drag and resize panels). The panels are Angular elements marked
 * `data-board-item="<id>"` inside this component; their header actions are elements marked
 * `data-board-actions="<id>"`. Both are moved into the board. The layout is kept in local
 * storage under `storageKey`.
 */
@Component({
  selector: 'app-board',
  template: `<div #board data-testid="board"></div>
    <div #stash class="stash"><ng-content /></div>`,
  styles: `
    :host {
      display: block;
    }
    .stash {
      display: none;
    }
  `,
})
export class BoardPanel implements OnDestroy {
  /** The panels in their default order and size. */
  readonly entries = input.required<readonly BoardEntry[]>();
  readonly storageKey = input<string>();

  private readonly mount = inject(MOUNT_BOARD);
  private readonly boardHost = viewChild.required<ElementRef<HTMLElement>>('board');
  private readonly stash = viewChild.required<ElementRef<HTMLElement>>('stash');
  private readonly handle = signal<BoardHandle | null>(null);
  private readonly layout = signal<BoardEntry[] | null>(null);
  private readonly content = new Map<string, HTMLElement>();
  private readonly actions = new Map<string, HTMLElement>();

  constructor() {
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const entries = this.layout() ?? load(this.storageKey(), this.entries());
      handle.render({
        entries,
        onContentHost: (id, el) => this.place(this.content, id, el),
        onActionsHost: (id, el) => this.place(this.actions, id, el),
        onChange: (next) => {
          this.layout.set(next);
          save(this.storageKey(), next);
        },
      });
    });
    void this.start();
  }

  private async start(): Promise<void> {
    // The projected content exists after the first view check.
    await Promise.resolve();
    const stash = this.stash().nativeElement;
    for (const el of Array.from(stash.querySelectorAll<HTMLElement>('[data-board-item]'))) {
      this.content.set(el.dataset['boardItem'] ?? '', el);
    }
    for (const el of Array.from(stash.querySelectorAll<HTMLElement>('[data-board-actions]'))) {
      this.actions.set(el.dataset['boardActions'] ?? '', el);
    }
    this.handle.set(await this.mount(this.boardHost().nativeElement));
  }

  /** Moves the Angular element of a panel into the slot React made for it. */
  private place(source: Map<string, HTMLElement>, id: string, slot: HTMLElement | null): void {
    const el = source.get(id);
    if (slot && el && el.parentElement !== slot) slot.appendChild(el);
  }

  ngOnDestroy(): void {
    this.handle()?.destroy();
  }
}
