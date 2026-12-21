// Tests of the Auth0 Action (task T1.19). The Action runs inside Auth0 and needs
// an account, so this is the check that can run anywhere: `node --test deploy/auth0`.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const action = require('./post-login-action.js');

function run({ appMetadata, userMetadata, roles }) {
  const claims = {};
  const denied = [];
  const event = {
    user: { app_metadata: appMetadata, user_metadata: userMetadata },
    authorization: roles === undefined ? undefined : { roles },
  };
  const api = {
    accessToken: { setCustomClaim: (name, value) => (claims[name] = value) },
    access: { deny: (reason) => denied.push(reason) },
  };
  return action.onExecutePostLogin(event, api).then(() => ({ claims, denied }));
}

const tenant = `${action.NAMESPACE}tenant`;
const roles = `${action.NAMESPACE}roles`;

test('the tenant and the mapped roles go into the access token', async () => {
  const { claims, denied } = await run({ appMetadata: { tenant: 'acme' }, roles: ['user', 'viewer'] });
  assert.deepEqual(denied, []);
  assert.equal(claims[tenant], 'acme');
  assert.deepEqual(claims[roles], ['user', 'viewer']);
});

test('a tenant with uppercase letters and underscores is preserved', async () => {
  const { claims, denied } = await run({ appMetadata: { tenant: 'org_AbC123' }, roles: ['user'] });
  assert.deepEqual(denied, []);
  assert.equal(claims[tenant], 'org_AbC123');
});

test('roles that are not mapped are not sent', async () => {
  const { claims } = await run({ appMetadata: { tenant: 'acme' }, roles: ['admin', 'viewer', 'billing'] });
  assert.deepEqual(claims[roles], ['viewer']);
});

test('a user without roles gets an empty list, so the backend answers 403', async () => {
  for (const given of [[], undefined]) {
    const { claims, denied } = await run({ appMetadata: { tenant: 'acme' }, roles: given });
    assert.deepEqual(denied, []);
    assert.deepEqual(claims[roles], []);
  }
});

test('a user without a valid tenant in app_metadata is denied and gets no claims', async () => {
  for (const appMetadata of [undefined, {}, { tenant: '' }, { tenant: 'Acme Inc' }, { tenant: 7 }, { tenant: ['acme'] }]) {
    const { claims, denied } = await run({ appMetadata, roles: ['user'] });
    assert.equal(denied.length, 1, JSON.stringify(appMetadata));
    assert.deepEqual(claims, {});
  }
});

test('the tenant is never read from user_metadata, which users can edit', async () => {
  const { claims, denied } = await run({ appMetadata: {}, userMetadata: { tenant: 'acme' }, roles: ['user'] });
  assert.equal(denied.length, 1);
  assert.deepEqual(claims, {});
});

test('the claims are namespaced as Auth0 requires', () => {
  assert.match(action.NAMESPACE, /^https:\/\/.+\/$/);
});

test('the Action and the guide contain no secrets and only placeholder addresses', () => {
  const files = [
    path.join(__dirname, 'post-login-action.js'),
    path.join(__dirname, '../../docs/guides/oidc-auth0.md'),
  ];
  for (const file of files) {
    const text = fs.readFileSync(file, 'utf8');
    assert.doesNotMatch(text, /client_secret\s*[:=]\s*['"]?[A-Za-z0-9_-]{16,}/i, file);
    assert.doesNotMatch(text, /\b[a-z0-9-]+\.(?:eu|us|au|jp)\.auth0\.com\b(?<!example\.(?:eu|us|au|jp)\.auth0\.com)/, `${file}: a tenant name that is not the placeholder "example"`);
  }
});
