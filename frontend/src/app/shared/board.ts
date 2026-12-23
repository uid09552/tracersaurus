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

type Stored = Omit<BoardEntry, 'title'>;

const isStored = (x: unknown): x is Stored =>
  typeof x === 'object' && x !== null && typeof (x as Stored).id === 'string';

/**
 * The panels to show, placed as stored. A panel without a stored place keeps
 * its default one; a stored panel that is not shown is left out.
 */
export function arrange(defaults: readonly BoardEntry[], stored: unknown): BoardEntry[] {
  const known = new Map(defaults.map((d) => [d.id, d]));
  const layout = (Array.isArray(stored) ? stored.filter(isStored) : [])
    .filter((s) => known.has(s.id))
    .map((s): BoardEntry => ({ ...known.get(s.id)!, ...s, title: known.get(s.id)!.title }));
  defaults.forEach((d, i) => {
    if (!layout.some((l) => l.id === d.id)) layout.splice(i, 0, { ...d });
  });
  return layout;
}

/** What to store after `shown` changed: panels hidden right now keep their place. */
export function remember(stored: unknown, shown: readonly BoardEntry[]): Stored[] {
  const next: Stored[] = shown.map(({ id, columnSpan, rowSpan, columnOffset }) => ({
    id,
    columnSpan,
    rowSpan,
    ...(columnOffset ? { columnOffset } : {}),
  }));
  (Array.isArray(stored) ? stored.filter(isStored) : []).forEach((s, i) => {
    if (!next.some((n) => n.id === s.id)) next.splice(i, 0, s);
  });
  return next;
}

/** Storage can be blocked or hold something else: then there is no stored layout. */
function read(key: string | undefined): unknown {
  if (!key) return null;
  try {
    return JSON.parse(localStorage.getItem(key) ?? 'null');
  } catch {
    return null;
  }
}

function write(key: string | undefined, layout: Stored[]): void {
  if (!key) return;
  try {
    localStorage.setItem(key, JSON.stringify(layout));
  } catch {
    // See read().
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
  /** The panels to show, in their default order and size. */
  readonly entries = input.required<readonly BoardEntry[]>();
  readonly storageKey = input<string>();

  private readonly mount = inject(MOUNT_BOARD);
  private readonly boardHost = viewChild.required<ElementRef<HTMLElement>>('board');
  private readonly stash = viewChild.required<ElementRef<HTMLElement>>('stash');
  private readonly handle = signal<BoardHandle | null>(null);
  /** The layout as stored, also held here in case the storage is blocked. */
  private readonly stored = signal<unknown>(null);
  private readonly content = new Map<string, HTMLElement>();
  private readonly actions = new Map<string, HTMLElement>();

  constructor() {
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const entries = arrange(this.entries(), this.stored() ?? read(this.storageKey()));
      handle.render({
        entries,
        onContentHost: (id, el) => this.place(this.content, id, el),
        onActionsHost: (id, el) => this.place(this.actions, id, el),
        onChange: (next) => {
          const layout = remember(this.stored() ?? read(this.storageKey()), next);
          this.stored.set(layout);
          write(this.storageKey(), layout);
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
