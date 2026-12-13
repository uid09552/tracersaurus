export const CALLBACK_PATH = '/auth/callback';

/**
 * Where to go after sign-in. Only a path inside this app is accepted, so a
 * crafted `state` can never send the user to another site (security.md, A01).
 */
export function safeReturnUrl(value: string | undefined): string {
  if (!value || !value.startsWith('/') || value.startsWith('//') || value.startsWith('/\\'))
    return '/';
  if (value.startsWith(CALLBACK_PATH)) return '/';
  return value;
}
