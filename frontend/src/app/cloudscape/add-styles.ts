const added = new Set<string>();

/**
 * Adds the stylesheets of a view that loads on demand (see scripts/cloudscape-styles.mjs),
 * each once. They go before the global stylesheet, so the app's own rules still win.
 */
export function addStyles(sheets: [key: string, css: string][]): void {
  const fresh = sheets.filter(([key]) => !added.has(key));
  if (fresh.length === 0) return;
  for (const [key] of fresh) added.add(key);
  const style = document.createElement('style');
  style.textContent = fresh.map(([, css]) => css).join('\n');
  document.head.prepend(style);
}
