/**
 * Calls `done` when an element matching `selector` is held for `ms`. A shorter
 * press stays an ordinary click; the click that ends a long one does nothing.
 * Returns how to stop listening.
 */
export function onLongPress(
  selector: string,
  done: () => void,
  ms = 800,
  root: Document = document,
): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let fired = false;
  const hit = (e: Event) => e.target instanceof Element && e.target.closest(selector) !== null;
  const cancel = () => clearTimeout(timer);
  const listeners: [string, (e: Event) => void][] = [
    [
      'pointerdown',
      (e) => {
        fired = false;
        if (!hit(e) || (e as PointerEvent).button !== 0) return;
        timer = setTimeout(() => {
          fired = true;
          done();
        }, ms);
      },
    ],
    ['pointerup', cancel],
    ['pointercancel', cancel],
    ['dragstart', (e) => hit(e) && e.preventDefault()],
    // A held finger opens the browser's link menu.
    ['contextmenu', (e) => hit(e) && e.preventDefault()],
    [
      'click',
      (e) => {
        if (!fired) return;
        fired = false;
        e.preventDefault();
        e.stopPropagation();
      },
    ],
  ];
  for (const [type, listener] of listeners) root.addEventListener(type, listener, true);
  return () => {
    cancel();
    for (const [type, listener] of listeners) root.removeEventListener(type, listener, true);
  };
}
