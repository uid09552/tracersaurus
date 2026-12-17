#!/usr/bin/env node
// Example data for local development. No dependencies, Node 20+.
//
//   node backend/scripts/dev-data.mjs bootstrap     fill the running dev backend through its REST API
//   node backend/scripts/dev-data.mjs nuke [--yes]  empty the local dev database
//
// bootstrap talks to TRACERSAURUS_URL (default http://127.0.0.1:8080, loopback only).
// nuke only ever talks to the dev database container (DEV_DB_NAME, default tracersaurus-dev-db).
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { createInterface } from 'node:readline/promises';

const BASE = (process.env.TRACERSAURUS_URL ?? 'http://127.0.0.1:8080').replace(/\/$/, '');
const DB = process.env.DEV_DB_NAME ?? 'tracersaurus-dev-db';

function fail(message) {
  console.error(`error: ${message}`);
  process.exit(1);
}

// ---- nuke -----------------------------------------------------------------

function psql(sql) {
  return execFileSync(
    'docker',
    ['exec', '-i', DB, 'psql', '-U', 'tracersaurus', '-d', 'tracersaurus', '-v', 'ON_ERROR_STOP=1', '-At'],
    { input: sql, encoding: 'utf8' },
  );
}

async function nuke() {
  if (!process.argv.includes('--yes')) {
    if (!process.stdin.isTTY) fail('not a terminal; pass --yes to confirm');
    const rl = createInterface({ input: process.stdin, output: process.stdout });
    const answer = await rl.question(`Delete ALL data in the dev database "${DB}"? Type yes: `);
    rl.close();
    if (answer.trim() !== 'yes') fail('aborted, nothing deleted');
  }
  // Tenants and users stay, so a running dev backend keeps working. So does the migration history.
  psql(`
    DO $$
    DECLARE names text;
    BEGIN
      SELECT string_agg(format('%I', tablename), ', ') INTO names FROM pg_tables
        WHERE schemaname = 'public'
          AND tablename NOT IN ('tenants', 'users', '__diesel_schema_migrations');
      IF names IS NOT NULL THEN EXECUTE 'TRUNCATE ' || names || ' CASCADE'; END IF;
    END $$;`);
  console.log(`nuked: ${DB} is empty`);
}

// ---- API helpers ----------------------------------------------------------

async function call(method, path, { body, headers = {}, type = 'application/json' } = {}) {
  for (let attempt = 0; ; attempt++) {
    const res = await fetch(`${BASE}/api/v1${path}`, {
      method,
      headers: { ...(body !== undefined && { 'content-type': type }), ...headers },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (res.status === 429 && attempt < 10) {
      const wait = Number(res.headers.get('retry-after') ?? 1);
      await new Promise((r) => setTimeout(r, wait * 1000));
      continue;
    }
    const text = await res.text();
    if (!res.ok) throw new Error(`${method} ${path} -> ${res.status} ${text}`);
    return { data: text ? JSON.parse(text) : null, etag: res.headers.get('etag') };
  }
}
const get = async (path) => (await call('GET', path)).data;
const post = async (path, body) => (await call('POST', path, { body })).data;
const put = async (path, body) => (await call('PUT', path, { body })).data;
async function patch(path, readPath, body) {
  const { etag } = await call('GET', readPath);
  return (await call('PATCH', path, { body, headers: { 'if-match': etag } })).data;
}

const day = (offset) => new Date(Date.now() + offset * 864e5).toISOString().slice(0, 10);
const at = (offset) => `${day(offset)}T00:00:01Z`;

async function project(name, description, labels, stageNames) {
  const p = await post('/projects', { name, description, labels, stages: stageNames });
  const { items } = await get(`/projects/${p.id}/stages`);
  return { id: p.id, stage: Object.fromEntries(items.map((s) => [s.name, s.id])) };
}

async function service(proj, name, description, { purl, optional = [], tags = {} } = {}) {
  const s = await post(`/projects/${proj.id}/services`, {
    name,
    description,
    ...(purl && { purl }),
    tags: { repo: `https://git.example.com/acme/${name}`, ...tags },
  });
  if (optional.length) {
    const path = `/services/${s.id}/stage-rules`;
    const { etag } = await call('GET', path);
    const items = Object.entries(proj.stage).map(([stage, stageId]) => ({
      stageId,
      requirement: optional.includes(stage) ? 'optional' : 'mandatory',
    }));
    await call('PUT', path, { body: { items }, headers: { 'if-match': etag } });
  }
  return { id: s.id, name, proj };
}

const event = (v, stage, fields) =>
  call('POST', `/service-versions/${v.id}/stage-events`, {
    body: { stageId: v.proj.stage[stage], ...fields },
    headers: { 'idempotency-key': randomUUID() },
  }).then((r) => r.data);

/**
 * `stages` maps a stage name to what happened there:
 *   { planned: d }               planned for today + d (negative and not released = late)
 *   { planned: d, released: d }  planned, then released
 *   { released: d }              released without a plan
 *   { skipped: 'reason' }        skipped (the stage must be optional for the service)
 */
async function version(svc, number, notes, stages) {
  const sv = await put(`/services/${svc.id}/versions/${number}`, {
    releaseNotes: `## ${svc.name} ${number}\n\n${notes}`,
    tags: { commit: randomUUID().slice(0, 7), pipeline: 'https://ci.example.com/run/1234' },
  });
  const v = { id: sv.id, proj: svc.proj };
  for (const [stage, s] of Object.entries(stages)) {
    if (s.planned !== undefined) await event(v, stage, { kind: 'planned', plannedDate: day(s.planned) });
    if (s.released !== undefined) await event(v, stage, { kind: 'released', actualAt: at(s.released) });
    if (s.skipped) await event(v, stage, { kind: 'skipped', reason: s.skipped });
  }
  return v;
}

const dependsOn = (v, target) =>
  post(`/service-versions/${v.id}/dependencies`, {
    target:
      typeof target === 'string'
        ? { kind: 'package', purl: target }
        : { kind: 'serviceVersion', serviceVersionId: target.id },
  });

async function upload(v, type, body) {
  let { data: sbom } = await call('POST', `/service-versions/${v.id}/sboms`, { body, type });
  for (let i = 0; sbom.status === 'pending'; i++) {
    if (i === 60) throw new Error(`SBOM ${sbom.id} was not parsed within 60 s`);
    await new Promise((r) => setTimeout(r, 1000));
    sbom = await get(`/sboms/${sbom.id}`);
  }
  if (sbom.status !== 'parsed') throw new Error(`SBOM ${sbom.id}: ${JSON.stringify(sbom.error)}`);
}

/** CycloneDX 1.6. `tree` is nested: { 'pkg:npm/a@1': { 'pkg:npm/b@2': {} } }. */
function cyclonedx(app, tree, extra = []) {
  const components = new Map();
  const edges = new Map([[app, new Set()]]);
  const walk = (parent, children) => {
    for (const [purl, sub] of Object.entries(children)) {
      const [path, ver] = purl.split(/@(?=[^@]*$)/);
      components.set(purl, {
        type: 'library',
        'bom-ref': purl,
        name: decodeURIComponent(path.split('/').pop()),
        version: ver,
        purl,
        licenses: [{ license: { id: purl.startsWith('pkg:cargo') ? 'Apache-2.0' : 'MIT' } }],
      });
      edges.get(parent).add(purl);
      if (!edges.has(purl)) edges.set(purl, new Set());
      walk(purl, sub);
    }
  };
  walk(app, tree);
  for (const c of extra) {
    components.set(c.name, { type: 'library', 'bom-ref': c.name, ...c });
    edges.get(app).add(c.name);
  }
  return {
    bomFormat: 'CycloneDX',
    specVersion: '1.6',
    version: 1,
    metadata: { component: { type: 'application', 'bom-ref': app, name: app } },
    components: [...components.values()],
    dependencies: [...edges].map(([ref, deps]) => ({ ref, dependsOn: [...deps] })),
  };
}

function spdx(name, purls) {
  const pkg = (id, purl) => ({
    SPDXID: `SPDXRef-${id}`,
    name: purl ? purl.split('/').pop().split('@')[0] : name,
    versionInfo: purl ? purl.split('@').pop() : '1.0.0',
    downloadLocation: 'NOASSERTION',
    licenseDeclared: 'Apache-2.0',
    ...(purl && {
      externalRefs: [{ referenceCategory: 'PACKAGE-MANAGER', referenceType: 'purl', referenceLocator: purl }],
    }),
  });
  const rel = (from, type, to) => ({ spdxElementId: from, relationshipType: type, relatedSpdxElement: to });
  return {
    spdxVersion: 'SPDX-2.3',
    dataLicense: 'CC0-1.0',
    SPDXID: 'SPDXRef-DOCUMENT',
    name,
    documentNamespace: `https://example.com/spdx/${name}`,
    creationInfo: { created: at(-1), creators: ['Tool: tracersaurus-dev-data'] },
    packages: [pkg('root'), ...purls.map((p, i) => pkg(`p${i}`, p))],
    relationships: [
      rel('SPDXRef-DOCUMENT', 'DESCRIBES', 'SPDXRef-root'),
      ...purls.map((_, i) => rel('SPDXRef-root', 'DEPENDS_ON', `SPDXRef-p${i}`)),
    ],
  };
}

async function train(proj, name, description, start, end, members, milestones) {
  const t = await put(`/projects/${proj.id}/trains/${encodeURIComponent(name)}`, {
    description,
    startDate: day(start),
    endDate: day(end),
  });
  for (const v of members) await call('PUT', `/trains/${t.id}/members/${v.id}`);
  for (const m of milestones) {
    const path = `/trains/${t.id}/milestones/${encodeURIComponent(m.name)}`;
    await put(path, { kind: m.kind, plannedDate: day(m.planned) });
    if (m.reached !== undefined) await post(`${path}/reached`, { reachedAt: at(m.reached) });
  }
}

// ---- bootstrap ------------------------------------------------------------

const STAGES = ['dev', 'qa', 'staging', 'prod'];
/** When in a train's window each stage happens, as a share of its length. */
const STAGE_AT = { dev: 0.2, qa: 0.45, staging: 0.68, prod: 0.9 };

/** Offsets in days from today: three trains are over, one is running, one is ahead. */
const TRAINS = [
  { name: 'Summer release', description: 'Guest checkout and wishlists', start: -150, end: -108 },
  { name: 'Late summer release', description: 'Vouchers and faster search', start: -107, end: -62 },
  { name: 'Autumn release', description: 'New pricing engine', start: -61, end: -15 },
  { name: 'Winter release', description: 'Redesigned product page', start: -14, end: 30 },
  { name: 'Spring release', description: 'Split payments', start: 31, end: 85 },
];

const POOLS = {
  npm: ['react@18.3.1', 'react-dom@18.3.1', 'axios@1.7.9', 'zod@3.23.8', 'date-fns@4.1.0', 'lodash@4.17.21', 'rxjs@7.8.1', 'uuid@11.0.3', 'i18next@24.0.5', 'follow-redirects@1.15.9', 'form-data@4.0.1', 'mime-types@2.1.35', 'mime-db@1.52.0', 'loose-envify@1.4.0', 'js-tokens@4.0.0', 'scheduler@0.23.2', 'tslib@2.8.1', 'asynckit@0.4.0', 'combined-stream@1.0.8', 'delayed-stream@1.0.0', 'proxy-from-env@1.1.0', 'immer@10.1.1'],
  cargo: ['axum@0.7.9', 'tokio@1.42.0', 'serde@1.0.215', 'serde_json@1.0.133', 'hyper@1.5.2', 'tower@0.5.2', 'tracing@0.1.41', 'mio@1.0.3', 'bytes@1.9.0', 'http@1.2.0', 'futures@0.3.31', 'uuid@1.11.0', 'chrono@0.4.39', 'reqwest@0.12.9', 'rustls@0.23.20', 'diesel@2.2.6', 'thiserror@2.0.8', 'anyhow@1.0.94', 'regex@1.11.1', 'itoa@1.0.14', 'memchr@2.7.4', 'smallvec@1.13.2'],
  golang: ['github.com/gin-gonic/gin@v1.10.0', 'github.com/jackc/pgx@v5.7.1', 'github.com/redis/go-redis@v9.7.0', 'github.com/google/uuid@v1.6.0', 'github.com/spf13/viper@v1.19.0', 'github.com/spf13/cobra@v1.8.1', 'github.com/stretchr/testify@v1.10.0', 'github.com/rs/zerolog@v1.33.0', 'github.com/go-chi/chi@v5.2.0', 'github.com/gorilla/websocket@v1.5.3', 'github.com/prometheus/client_golang@v1.20.5', 'golang.org/x/net@v0.33.0', 'golang.org/x/sync@v0.10.0', 'golang.org/x/text@v0.21.0', 'golang.org/x/crypto@v0.31.0', 'golang.org/x/sys@v0.28.0', 'google.golang.org/grpc@v1.69.0', 'google.golang.org/protobuf@v1.36.0', 'gopkg.in/yaml@v3.0.1', 'github.com/segmentio/kafka-go@v0.4.47', 'github.com/shopspring/decimal@v1.4.0', 'go.uber.org/zap@v1.27.0'],
  pypi: ['fastapi@0.115.6', 'uvicorn@0.34.0', 'pydantic@2.10.4', 'numpy@2.1.3', 'pandas@2.2.3', 'scikit-learn@1.5.2', 'scipy@1.14.1', 'sqlalchemy@2.0.36', 'httpx@0.28.1', 'redis@5.2.1', 'jinja2@3.1.5', 'markupsafe@3.0.2', 'starlette@0.41.3', 'anyio@4.7.0', 'click@8.1.8', 'joblib@1.4.2', 'threadpoolctl@3.5.0', 'pytz@2024.2', 'tzdata@2024.2', 'idna@3.10', 'certifi@2024.12.14', 'h11@0.14.0'],
  maven: ['org.postgresql/postgresql@42.7.4', 'com.fasterxml.jackson.core/jackson-databind@2.18.2', 'com.fasterxml.jackson.core/jackson-core@2.18.2', 'com.fasterxml.jackson.core/jackson-annotations@2.18.2', 'org.springframework/spring-core@6.2.1', 'org.springframework/spring-web@6.2.1', 'org.springframework/spring-context@6.2.1', 'org.slf4j/slf4j-api@2.0.16', 'ch.qos.logback/logback-classic@1.5.15', 'ch.qos.logback/logback-core@1.5.15', 'com.zaxxer/HikariCP@6.2.1', 'org.flywaydb/flyway-core@11.1.0', 'io.micrometer/micrometer-core@1.14.2', 'org.apache.kafka/kafka-clients@3.9.0', 'com.google.guava/guava@33.4.0-jre', 'org.apache.commons/commons-lang3@3.17.0', 'commons-io/commons-io@2.18.0', 'org.hibernate.orm/hibernate-core@6.6.4'],
};

/**
 * The services, bottom of the dependency tree first: `uses` names services above
 * in this list. `components` is how many packages the SBOM of each version holds.
 */
const SERVICES = [
  { name: 'auth-service', description: 'OIDC token exchange', eco: 'cargo', major: 2, components: 14, uses: [] },
  { name: 'ledger', description: 'Double-entry bookkeeping', eco: 'maven', major: 3, components: 18, uses: ['auth-service'] },
  { name: 'inventory', description: 'Stock levels and reservations', eco: 'golang', major: 2, components: 16, uses: ['auth-service'] },
  { name: 'notification', description: 'E-mail and push messages', eco: 'golang', major: 1, components: 11, uses: ['auth-service'], optional: ['qa', 'staging'] },
  { name: 'payment-gateway', description: 'Card and SEPA payments', eco: 'cargo', major: 4, components: 20, uses: ['ledger', 'auth-service'] },
  { name: 'search-indexer', description: 'Product search index', eco: 'pypi', major: 1, components: 15, uses: ['inventory'], optional: ['qa', 'staging'] },
  { name: 'catalog-api', description: 'Products and prices', eco: 'golang', major: 1, components: 19, uses: ['inventory', 'search-indexer'] },
  { name: 'checkout-api', description: 'Cart and order placement', eco: 'cargo', major: 2, components: 17, uses: ['payment-gateway', 'inventory', 'notification'] },
  { name: 'recommender', description: 'Product recommendations', eco: 'pypi', major: 0, components: 12, uses: ['catalog-api'] },
  { name: 'storefront', description: 'Web shop frontend', eco: 'npm', major: 3, components: 20, uses: ['checkout-api', 'catalog-api', 'recommender', 'auth-service'] },
];

const purlsOf = (svc) => POOLS[svc.eco].slice(0, svc.components).map((p) => `pkg:${svc.eco}/${p}`);

/** A third of the packages are direct; the others hang below them, some two levels deep. */
function treeOf(purls) {
  const direct = Math.ceil(purls.length / 3);
  const nodes = purls.map(() => ({}));
  const tree = {};
  purls.forEach((purl, i) => {
    const parent = i < direct ? tree : nodes[Math.floor((i - direct) / 2)];
    parent[purl] = nodes[i];
  });
  return tree;
}

async function bootstrap() {
  if (!['127.0.0.1', 'localhost', '[::1]'].includes(new URL(BASE).hostname))
    fail(`refusing to write example data to ${BASE}: loopback only`);
  const me = await get('/me').catch(() => fail(`no backend at ${BASE}. Start it with "make dev".`));
  if (!me.devMode) fail(`${BASE} is not running in dev mode`);
  if ((await get('/projects?limit=1')).items.length)
    fail('the database already has projects. Run "make nuke" first.');

  const step = (text) => console.log(`  ${text}`);

  step('project and stages');
  const shop = await project('Online Shop', 'Customer-facing web shop', ['team-commerce', 'critical'], STAGES);

  step(`${SERVICES.length} services, one version of each per release train, with stage events`);
  /** versions[train index][service name] */
  const versions = TRAINS.map(() => ({}));
  for (const def of SERVICES) {
    const svc = await service(shop, def.name, def.description, {
      optional: def.optional,
      tags: { ecosystem: def.eco },
    });
    for (const [t, tr] of TRAINS.entries()) {
      const stages = {};
      for (const stage of STAGES) {
        const planned = Math.round(tr.start + (tr.end - tr.start) * STAGE_AT[stage]);
        if (t === 2 && def.optional?.includes(stage)) {
          stages[stage] = { skipped: 'Hotfix goes straight to prod' };
          continue;
        }
        // Planned in the past and not released: late.
        const late = t === 3 && stage === 'qa' && ['catalog-api', 'payment-gateway'].includes(def.name);
        stages[stage] =
          late ? { planned: -3 } : planned <= 0 ? { planned, released: planned } : { planned };
        if (late) {
          stages.staging = { planned: 12 };
          stages.prod = { planned: 24 };
          break;
        }
      }
      versions[t][def.name] = await version(svc, `${def.major}.${t + 1}.0`, `* ${tr.description}`, stages);
    }
    step(`  ${def.name}`);
  }

  // A corrected release time: the second event supersedes the first.
  const corrected = versions[2].storefront;
  const first = (await get(`/service-versions/${corrected.id}/stage-events?stageId=${shop.stage.prod}`)).items.find((e) => e.kind === 'released');
  const prodDay = Math.round(TRAINS[2].start + (TRAINS[2].end - TRAINS[2].start) * STAGE_AT.prod);
  await event(corrected, 'prod', { kind: 'released', actualAt: at(prodDay + 1), supersedes: first.id, reason: 'Pipeline reported the wrong day' });

  step('dependencies between services');
  for (const members of versions)
    for (const def of SERVICES)
      for (const used of def.uses) await dependsOn(members[def.name], members[used]);

  step('SBOMs with 10 to 20 components per service version (the worker parses them)');
  for (const members of versions) {
    await Promise.all(
      SERVICES.map((def) => {
        const purls = purlsOf(def);
        return def.eco === 'maven'
          ? upload(members[def.name], 'application/spdx+json', spdx(def.name, purls))
          : upload(members[def.name], 'application/vnd.cyclonedx+json', cyclonedx(def.name, treeOf(purls)));
      }),
    );
  }

  const serde = (await get(`/packages?purl=${encodeURIComponent('pkg:cargo/serde@1.0.215')}`)).items[0];
  if (serde)
    await patch(`/packages/${serde.id}`, `/packages/${serde.id}`, {
      tags: { 'license-file': 'https://oss.example.com/serde/1.0.215/LICENSE', approved: 'yes' },
    });

  step(`${TRAINS.length} release trains with milestones`);
  for (const [t, tr] of TRAINS.entries()) {
    const span = tr.end - tr.start;
    const milestone = (name, kind, share) => {
      const planned = Math.round(tr.start + span * share);
      // The running train keeps one milestone that is late.
      const open = planned > 0 || (t === 3 && kind === 'review');
      return { name, kind, planned, ...(!open && { reached: planned }) };
    };
    await train(shop, tr.name, tr.description, tr.start, tr.end, Object.values(versions[t]), [
      milestone('Feature freeze', 'code-freeze', 0.15),
      milestone('Security review', 'review', 0.28),
      milestone('Staging gate', 'gate', 0.65),
      milestone('Go live', 'go-live', 0.92),
    ]);
  }

  step('an API key');
  await post('/me/api-keys', { name: 'example-dashboard', role: 'viewer', expiresAt: at(90) });

  console.log(`
Done: 1 project, 4 stages, 10 services, 50 service versions, 5 release trains.
Open http://localhost:4200. Good places to look:
  Dependency tree / graph   storefront 3.4.0 > checkout-api > payment-gateway > ledger > auth-service
  Who depends on this       auth-service 2.4.0 (with transitive on), or package serde
  Explore                   Search > Explore, 6 or 12 months for the older trains
  Schedule, late entries    catalog-api 1.4.0 and payment-gateway 4.4.0 (qa)
  Skipped stages            search-indexer 1.3.0, notification 1.3.0
  Corrected event           storefront 3.3.0, prod
  Trains and timeline       3 past, Winter running (one late milestone), Spring ahead`);
}

const command = process.argv[2];
if (command === 'nuke') await nuke();
else if (command === 'bootstrap') await bootstrap().catch((e) => fail(e.message));
else fail('usage: dev-data.mjs bootstrap | nuke [--yes]');
