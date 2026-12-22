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
  private readonly slots = new Map<string, HTMLElement>();
  private observer: MutationObserver | undefined;
  private testid: string | null = null;

  constructor() {
    // The old element API, so code that holds the host element keeps working.
    const el = this.host.nativeElement as HTMLElement & {
      showModal(): Promise<void>;
      dismissModal(): Promise<void>;
    };
    // The test id moves to the body of the dialog: that is what a reader (or a test) sees.
    this.testid = el.getAttribute('data-testid');
    if (this.testid) el.setAttribute('data-modal-id', this.testid);
    el.removeAttribute('data-testid');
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
      // The header, body and footer can be swapped by `@if` blocks: new ones appear in the
      // stash, and are moved into their slot.
      this.observer = new MutationObserver(() => this.sync());
      this.observer.observe(this.stash().nativeElement, { childList: true });
      this.handle.set(await this.mount(this.view().nativeElement));
    })();
    return this.ready;
  }

  /** Moves the Angular element of a part into its slot; a slot that goes away gives it back. */
  private place(tag: string, slot: HTMLElement | null): void {
    const old = this.slots.get(tag);
    if (!slot) {
      if (old) {
        for (const child of Array.from(old.children)) this.stash().nativeElement.appendChild(child);
        this.slots.delete(tag);
      }
      return;
    }
    this.slots.set(tag, slot);
    this.sync();
  }

  /**
   * The content arrives after the dialog opened, so the dialog could not move the focus into
   * it. Without that, Escape and the focus trap do nothing: put the focus in the dialog.
   */
  private focusInside(slot: HTMLElement): void {
    const dialog = slot.closest<HTMLElement>('[role="dialog"]');
    if (!dialog || dialog.contains(document.activeElement)) return;
    const first = slot.querySelector<HTMLElement>('input, textarea, select, button');
    if (first) first.focus();
    else {
      dialog.tabIndex = -1;
      dialog.focus();
    }
  }

  private sync(): void {
    const stash = this.stash().nativeElement;
    for (const [tag, slot] of this.slots) {
      const el = stash.querySelector<HTMLElement>(`:scope > ${tag}`);
      if (!el) continue;
      // The dialog has its own close button.
      if (tag === 'ix-modal-header') el.setAttribute('hide-close', '');
      if (tag === 'ix-modal-content' && this.testid) el.setAttribute('data-testid', this.testid);
      slot.replaceChildren(el);
      if (tag === 'ix-modal-content') this.focusInside(slot);
    }
  }

  ngOnDestroy(): void {
    this.observer?.disconnect();
    this.handle()?.destroy();
  }
}
