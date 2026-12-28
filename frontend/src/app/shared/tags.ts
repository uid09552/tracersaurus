/** A tag as shown: a link to its address, or the text `key: value` (REQ-REL-007). */
export interface TagView {
  key: string;
  value: string;
  /** The parsed address, when the tag is a link. */
  href?: string;
  label: string;
}

/**
 * Tag values are untrusted text. None of these may be anywhere in a link: white space, quotes,
 * angle brackets, backslashes, control, format and text-direction characters.
 */
const FORBIDDEN = /[\s"'`<>\\\p{Cc}\p{Cf}\p{Bidi_Control}]/u;
/** Lower case scheme, then an authority that is not empty and has no `@` (no credentials). */
const ADDRESS = /^https?:\/\/[^/?#@]+([/?#]|$)/;

/** The address of a value that is, as a whole, an absolute http or https URL; else `null`. */
export function linkOf(value: string): URL | null {
  if (FORBIDDEN.test(value) || !ADDRESS.test(value)) return null;
  try {
    return new URL(value);
  } catch {
    return null;
  }
}

/** Links first, then by key. */
export function tagViews(tags: Record<string, string>): TagView[] {
  return Object.entries(tags)
    .map(([key, value]): TagView => {
      const url = linkOf(value);
      return url
        ? { key, value, href: url.href, label: `${key} · ${url.host}` }
        : { key, value, label: `${key}: ${value}` };
    })
    .sort((a, b) => Number(!!b.href) - Number(!!a.href) || a.key.localeCompare(b.key));
}
