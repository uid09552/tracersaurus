/** Where the browser keeps whether the reader left the side navigation open. */
export const NAV_OPEN_KEY = 'tracersaurus.navigation-open';

/** Closed unless the reader opened it (REQ-NAV-003). */
export function readNavOpen(): boolean {
  try {
    return localStorage.getItem(NAV_OPEN_KEY) === '1';
  } catch {
    return false; // storage unavailable (private mode)
  }
}

export function storeNavOpen(open: boolean): void {
  try {
    localStorage.setItem(NAV_OPEN_KEY, open ? '1' : '0');
  } catch {
    // storage unavailable: the choice lasts for this page only
  }
}
