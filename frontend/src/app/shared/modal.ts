import {
  CUSTOM_ELEMENTS_SCHEMA,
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
import type { ModalHandle } from '../cloudscape/modal-view';

/** Loads and mounts the Cloudscape modal. A token so tests can replace the React tree. */
export const MOUNT_MODAL = new InjectionToken<(host: HTMLElement) => Promise<ModalHandle>>(
  'MOUNT_MODAL',
  {
    providedIn: 'root',
    factory: () => async (host) => (await import('../cloudscape/modal-view')).mountModal(host),
  },
);

/**
 * A Cloudscape modal. Put `<ix-modal-header>`, `<ix-modal-content>` and `<ix-modal-footer>`
 * inside it (they are only containers); each is shown in its place in the dialog. Open it
 * with `showModal()` and close it with `dismissModal()`; `dialogDismiss` fires when the
 * reader closes it with the X, Escape or a click outside, `dialogClose` whenever it closes.
 */
@Component({
  selector: 'app-modal',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `<div #view></div>
    <div #stash class="stash"><ng-content /></div>`,
  styles: `
    :host {
      display: block;
    }
    .stash {
      display: none;
    }
    ix-modal-header,
    ix-modal-content,
    ix-modal-footer {
      display: block;
    }
  `,
})
export class AppModal implements OnDestroy {
  /** Kept for the old markup: "720" and larger is a large dialog. */
  readonly size = input<'small' | 'medium' | 'large' | string>('medium');
  readonly dialogDismiss = output<void>();
  readonly dialogClose = output<void>();

  private readonly mount = inject(MOUNT_MODAL);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly view = viewChild.required<ElementRef<HTMLElement>>('view');
  private readonly stash = viewChild.required<ElementRef<HTMLElement>>('stash');
  private readonly handle = signal<ModalHandle | null>(null);
  private readonly visible = signal(false);
  private readonly parts = new Map<string, HTMLElement>();

  constructor() {
    // The old element API, so code that holds the host element keeps working.
    const el = this.host.nativeElement as HTMLElement & {
      showModal(): Promise<void>;
      dismissModal(): Promise<void>;
    };
    el.showModal = () => this.showModal();
    el.dismissModal = () => this.dismissModal();
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const size = this.size();
      handle.render({
        visible: this.visible(),
        size: size === 'small' || size === 'medium' || size === 'large' ? size : 'large',
        onDismiss: () => {
          this.close();
          this.dialogDismiss.emit();
        },
        onHeaderHost: (slot) => this.place('ix-modal-header', slot),
        onBodyHost: (slot) => this.place('ix-modal-content', slot),
        onFooterHost: (slot) => this.place('ix-modal-footer', slot),
      });
    });
    void this.start();
  }

  /** The element, like the `ElementRef` of the old markup. */
  get nativeElement(): HTMLElement {
    return this.host.nativeElement;
  }

  async showModal(): Promise<void> {
    await this.ready;
    this.visible.set(true);
  }

  async dismissModal(): Promise<void> {
    await this.ready;
    this.close();
  }

  private close(): void {
    if (!this.visible()) return;
    this.visible.set(false);
    this.dialogClose.emit();
  }

  private ready: Promise<void> = Promise.resolve();

  private start(): Promise<void> {
    this.ready = (async () => {
      await Promise.resolve();
      const stash = this.stash().nativeElement;
      for (const tag of ['ix-modal-header', 'ix-modal-content', 'ix-modal-footer']) {
        const el = stash.querySelector<HTMLElement>(`:scope > ${tag}`);
        if (el) this.parts.set(tag, el);
      }
      this.handle.set(await this.mount(this.view().nativeElement));
    })();
    return this.ready;
  }

  private place(tag: string, slot: HTMLElement | null): void {
    const el = this.parts.get(tag);
    if (slot && el && el.parentElement !== slot) slot.appendChild(el);
  }

  ngOnDestroy(): void {
    this.handle()?.destroy();
  }
}
