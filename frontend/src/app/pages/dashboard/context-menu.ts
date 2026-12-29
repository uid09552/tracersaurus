import { Component, ElementRef, HostListener, inject, signal } from '@angular/core';

export interface MenuItem {
  id: string;
  label: string;
  /** A heading shown above the first item of each group. */
  group?: string;
}

/**
 * A context menu at a screen position (REQ-DSH-029 to 031). Opened by the page
 * with [open]; the arrow keys, Home and End move, Enter or a click picks,
 * Escape closes and gives the focus back to what had it. A click elsewhere,
 * scrolling or resizing closes it.
 */
@Component({
  selector: 'app-context-menu',
  template: `
    @if (items().length > 0) {
      <ul
        role="menu"
        tabindex="-1"
        class="menu"
        data-testid="context-menu"
        [style.left.px]="x()"
        [style.top.px]="y()"
        (keydown)="key($event)"
      >
        @for (item of items(); track item.id; let i = $index) {
          @if (item.group && item.group !== items()[i - 1]?.group) {
            <li role="presentation" class="group">{{ item.group }}</li>
          }
          <li role="none">
            <button type="button" role="menuitem" [attr.data-item]="item.id" (click)="pick(item)">
              {{ item.label }}
            </button>
          </li>
        }
      </ul>
    }
  `,
  styles: `
    .menu {
      position: fixed;
      z-index: 1000;
      min-width: 14rem;
      max-height: calc(100vh - 1rem);
      overflow-y: auto;
      margin: 0;
      padding: 0.25rem 0;
      list-style: none;
      background: var(--cs-container);
      border: 1px solid var(--cs-border);
      border-radius: 0.5rem;
      box-shadow: 0 8px 24px rgb(15 30 60 / 18%);
    }
    .group {
      padding: 0.4rem 1rem 0.2rem;
      color: var(--cs-secondary);
      font-size: 0.75rem;
      font-weight: 700;
      text-transform: uppercase;
    }
    .group:not(:first-child) {
      border-top: 1px solid var(--cs-border);
    }
    button {
      all: unset;
      box-sizing: border-box;
      display: block;
      width: 100%;
      padding: 0.55rem 1rem;
      cursor: pointer;
      color: var(--cs-heading);
      font-size: 0.875rem;
    }
    button:hover,
    button:focus-visible {
      background: var(--cs-selected);
      outline: none;
    }
  `,
})
export class ContextMenu {
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly items = signal<MenuItem[]>([]);
  protected readonly x = signal(0);
  protected readonly y = signal(0);
  private picked: ((id: string) => void) | undefined;
  private opener: HTMLElement | undefined;
  /** Where the page was scrolled when the menu opened. */
  private scrolledAt = { x: 0, y: 0 };

  /** Shows the menu at the screen position; `onPick` gets the chosen item's ID. */
  open(x: number, y: number, items: MenuItem[], onPick: (id: string) => void): void {
    this.opener = document.activeElement as HTMLElement | undefined;
    // Keep it on screen (about 2.5 rem per item, 2 rem per group heading).
    const groups = new Set(items.map((i) => i.group).filter(Boolean)).size;
    const height = items.length * 40 + groups * 32 + 16;
    this.x.set(Math.max(0, Math.min(x, window.innerWidth - 240)));
    this.y.set(Math.max(0, Math.min(y, window.innerHeight - height)));
    this.picked = onPick;
    this.scrolledAt = { x: window.scrollX, y: window.scrollY };
    this.items.set(items);
    setTimeout(() => this.buttons()[0]?.focus());
  }

  close(restoreFocus = true): void {
    if (this.items().length === 0) return;
    this.items.set([]);
    if (restoreFocus && this.opener?.isConnected) this.opener.focus();
  }

  protected pick(item: MenuItem): void {
    const done = this.picked;
    this.close(false);
    done?.(item.id);
  }

  private buttons(): HTMLElement[] {
    return Array.from(this.host.nativeElement.querySelectorAll<HTMLElement>('[role="menuitem"]'));
  }

  protected key(event: KeyboardEvent): void {
    const buttons = this.buttons();
    const at = buttons.indexOf(document.activeElement as HTMLElement);
    const move = (index: number) => {
      event.preventDefault();
      buttons[(index + buttons.length) % buttons.length]?.focus();
    };
    switch (event.key) {
      case 'ArrowDown':
        return move(at + 1);
      case 'ArrowUp':
        return move(at - 1);
      case 'Home':
        return move(0);
      case 'End':
        return move(buttons.length - 1);
      case 'Escape':
        event.preventDefault();
        return this.close();
      case 'Tab':
        return this.close(false);
    }
  }

  @HostListener('document:pointerdown', ['$event'])
  protected outside(event: Event): void {
    if (!this.host.nativeElement.contains(event.target as Node)) this.close(false);
  }

  @HostListener('window:resize')
  protected away(): void {
    this.close(false);
  }

  /**
   * Scrolling closes the menu. A scroll event that only reports a scroll done before the menu
   * opened (the browser scrolls a focused row into view on the mouse press) does not.
   */
  @HostListener('window:scroll')
  protected scrolled(): void {
    if (window.scrollX !== this.scrolledAt.x || window.scrollY !== this.scrolledAt.y) {
      this.close(false);
    }
  }
}
