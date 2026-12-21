/**
 * Auth0 Action for Tracersaurus: trigger "Login / Post Login".
 *
 * Adds the tenant and the roles to the ACCESS token (not the ID token) as
 * custom claims under a namespace that you own. Auth0 only accepts custom
 * claims with a namespace (a URL). Copy this file into an Action in the Auth0
 * dashboard (docs/guides/oidc-auth0.md); nothing here is a secret.
 *
 * Replace NAMESPACE with a URL you control. It does not have to resolve. The
 * backend reads `<NAMESPACE>tenant` and `<NAMESPACE>roles` (tenant_claim and
 * role_claim in its configuration).
 */

const NAMESPACE = 'https://tracersaurus.example.org/';

/** Auth0 role name -> Tracersaurus role. Roles not listed here are not sent. */
const ROLE_MAP = {
  viewer: 'viewer',
  user: 'user',
  // 'Tracersaurus Reader': 'viewer',
  // 'Tracersaurus Editor': 'user',
};

/** Tenant names are ASCII letters, digits, hyphens and underscores (docs/guides/tenants.md). */
const TENANT = /^[A-Za-z][A-Za-z0-9_-]{1,61}[A-Za-z0-9]$/;

exports.onExecutePostLogin = async (event, api) => {
  // The tenant lives in app_metadata, which only administrators can change.
  // Never read it from user_metadata: users can edit that themselves.
  const tenant = event.user.app_metadata && event.user.app_metadata.tenant;
  if (typeof tenant !== 'string' || !TENANT.test(tenant)) {
    api.access.deny('This account is not assigned to a tenant.');
    return;
  }

  const assigned = (event.authorization && event.authorization.roles) || [];
  const roles = [...new Set(assigned.map((name) => ROLE_MAP[name]).filter(Boolean))];

  api.accessToken.setCustomClaim(`${NAMESPACE}tenant`, tenant);
  api.accessToken.setCustomClaim(`${NAMESPACE}roles`, roles);
};

exports.NAMESPACE = NAMESPACE;
