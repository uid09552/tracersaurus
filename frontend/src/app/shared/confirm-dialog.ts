import { AppModal } from './modal';
import { CUSTOM_ELEMENTS_SCHEMA, Component, ElementRef, signal, viewChild } from '@angular/core';

interface Modal extends HTMLElement {
  showModal(): Promise<void>;
  dismissModal(): Promise<void>;
}

/** "Are you sure?" before something is deleted. `ask` answers true only for the confirm button. */
@Component({
  imports: [AppModal],
  selector: 'app-confirm-dialog',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <app-modal
      size="720"
      #modal
      data-testid="confirm-dialog"
      (dialogClose)="settle(false)"
      (dialogDismiss)="settle(false)"
    >
      <ix-modal-header>{{ title() }}</ix-modal-header>
      <ix-modal-content>{{ text() }}</ix-modal-content>
      <ix-modal-footer>
        <ix-button variant="secondary" data-testid="confirm-cancel" (click)="settle(false)"
          >Cancel</ix-button
        >
        <ix-button variant="danger-primary" data-testid="confirm-ok" (click)="settle(true)">{{
          action()
        }}</ix-button>
      </ix-modal-footer>
    </app-modal>
  `,
})
export class ConfirmDialog {
  private readonly modal = viewChild.required<ElementRef<Modal>>('modal');
  protected readonly title = signal('');
  protected readonly text = signal('');
  protected readonly action = signal('Delete');
  private answer: ((yes: boolean) => void) | null = null;

  ask(title: string, text: string, action = 'Delete'): Promise<boolean> {
    this.answer?.(false);
    this.title.set(title);
    this.text.set(text);
    this.action.set(action);
    return new Promise((resolve) => {
      this.answer = resolve;
      void this.modal().nativeElement.showModal();
    });
  }

  protected settle(yes: boolean): void {
    const answer = this.answer;
    if (!answer) return;
    this.answer = null;
    void this.modal().nativeElement.dismissModal();
    answer(yes);
  }
}
