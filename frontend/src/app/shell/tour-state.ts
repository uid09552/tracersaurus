import { Injectable, signal } from '@angular/core';

const STORAGE_KEY = 'tracersaurus.tour';

function stored(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) === 'open';
  } catch {
    return false; // Storage can be blocked; the tour then does not survive a reload.
  }
}

/** Whether the guided tour is shown. It stays open across pages and reloads until closed. */
@Injectable({ providedIn: 'root' })
export class TourState {
  readonly open = signal(stored());

  set(open: boolean): void {
    this.open.set(open);
    try {
      localStorage.setItem(STORAGE_KEY, open ? 'open' : 'closed');
    } catch {
      // See stored().
    }
  }
}
