import {
  Component,
  ElementRef,
  InjectionToken,
  OnDestroy,
  effect,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import type { ReleasesTableHandle } from '../../cloudscape/releases-table-view';
import type { ReleaseRow } from './release-row';

/** Loads and mounts the Cloudscape table of releases. A token so tests can replace it. */
export const MOUNT_RELEASES_TABLE = new InjectionToken<
  (host: HTMLElement) => Promise<ReleasesTableHandle>
>('MOUNT_RELEASES_TABLE', {
  providedIn: 'root',
  factory: () => async (host) =>
    (await import('../../cloudscape/releases-table-view')).mountReleasesTable(host),
});

@Component({
  selector: 'app-releases-table',
  template: `<div
    #table
    class="releases-table"
    data-testid="releases-table"
    (contextmenu)="contextMenu($event)"
  ></div>`,
  styles: `
    :host {
      display: block;
      min-width: 0;
    }
  `,
})
export class ReleasesTable implements OnDestroy {
  readonly rows = input.required<readonly ReleaseRow[]>();
  readonly openId = input<string | null>(null);
  readonly sortColumn = input('date');
  readonly sortDescending = input(false);
  readonly sorted = output<string>();
  readonly service = output<ReleaseRow>();
  readonly version = output<ReleaseRow>();
  readonly dependencies = output<ReleaseRow>();
  readonly menu = output<{ id: string; x: number; y: number }>();

  private readonly mount = inject(MOUNT_RELEASES_TABLE);
  private readonly host = viewChild.required<ElementRef<HTMLElement>>('table');
  private readonly handle = signal<ReleasesTableHandle | null>(null);
  private destroyed = false;

  constructor() {
    effect(() => {
      this.handle()?.render({
        rows: this.rows(),
        openId: this.openId(),
        sortColumn: this.sortColumn(),
        sortDescending: this.sortDescending(),
        onSort: (c) => this.sorted.emit(c),
        onService: (row) => this.service.emit(row),
        onVersion: (row) => this.version.emit(row),
        onDependencies: (row) => this.dependencies.emit(row),
        onMenu: (row, x, y) => this.menu.emit({ id: row.id, x, y }),
      });
    });
    void this.start();
  }

  /** Right click on a row (REQ-REL-011). Links keep the browser's menu, to open in a new tab. */
  protected contextMenu(event: MouseEvent): void {
    const target = event.target as Element;
    if (target.closest('a[href]')) return;
    const id = target.closest('tr')?.querySelector<HTMLElement>('[data-release]')?.dataset[
      'release'
    ];
    if (!id) return;
    event.preventDefault();
    this.menu.emit({ id, x: event.clientX, y: event.clientY });
  }

  private async start(): Promise<void> {
    await Promise.resolve();
    const handle = await this.mount(this.host().nativeElement);
    if (this.destroyed) handle.destroy();
    else this.handle.set(handle);
  }

  ngOnDestroy(): void {
    this.destroyed = true;
    this.handle()?.destroy();
  }
}
