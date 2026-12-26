/** The curl commands a pipeline needs for one service (REQ-SVC-007). */
import { KEY_PLACEHOLDER } from './keys.logic';

export interface Snippet {
  id:
    | 'register'
    | 'plan'
    | 'list'
    | 'add'
    | 'update'
    | 'get'
    | 'archive'
    | 'restore'
    | 'release'
    | 'sbom';
  title: string;
  command: string;
}

/** A stage name is user text: without line breaks it cannot leave its comment. */
const oneLine = (text: string) => text.replace(/[\p{Cc}\u2028\u2029]+/gu, ' ');

/**
 * The key is read from the shell variable, in double quotes so that it expands:
 * the secret never has to be typed into a command.
 */
function curl(method: string, url: string, headers: string[] = [], data?: string): string {
  const lines = [
    `curl${method === 'GET' ? '' : ` -X ${method}`} '${url}'`,
    `-H "X-API-Key: ${KEY_PLACEHOLDER}"`,
    ...headers.map((h) => `-H ${h}`),
    ...(data ? [data] : []),
  ];
  return lines.join(' \\\n  ');
}

/** Text in single quotes for the shell, which leaves everything but `'` alone. */
const quote = (text: string) => `'${text.replaceAll("'", `'\\''`)}'`;

/**
 * The one call a pipeline needs. The names are user text: JSON-encoded they
 * stay on their line, and quoted they stay in the argument. The server refuses
 * the version, so the command does nothing until it is filled in.
 */
function releaseCall(api: string, service: SnippetTarget, stage?: string, extra = {}): string {
  const body = {
    project: service.projectId,
    service: service.name,
    version: '<version>',
    ...(stage === undefined ? {} : { stage }),
    ...extra,
  };
  const fields = Object.entries(body).map(
    ([k, v]) => `  ${JSON.stringify(k)}: ${JSON.stringify(v)}`,
  );
  return curl(
    'POST',
    `${api}/releases`,
    [`'Content-Type: application/json'`],
    `-d ${quote(`{\n${fields.join(',\n')}\n}`)}`,
  );
}

export interface SnippetTarget {
  projectId: string;
  id: string;
  name: string;
}

export function versionSnippets(
  origin: string,
  service: SnippetTarget,
  stages: { id: string; name: string }[],
): Snippet[] {
  const api = `${origin}/api/v1`;
  const serviceId = service.id;
  const stage = stages.at(0)?.name;
  const stageNames = stages.length
    ? `# stage: ${stages.map((s) => oneLine(s.name)).join(', ')}\n`
    : '';
  const add = `${api}/services/${serviceId}/versions/1.0.0`;
  const one = `${api}/service-versions/VERSION_ID`;
  const json = `'Content-Type: application/json'`;
  const body = (text: string) => `-d '${text}'`;
  const change = (data: string) =>
    '# ETAG: from the response headers of "Get one version"\n' +
    curl('PATCH', one, [json, `'If-Match: "ETAG"'`], body(data));
  const stageList = stages.map((s) => `# ${oneLine(s.name)}: ${s.id}`).join('\n');
  return [
    {
      id: 'register',
      title: 'Register a release (one call)',
      command:
        '# Creates the service and the version if they do not exist. Safe to repeat.\n' +
        stageNames +
        '# Optional: date (YYYY-MM-DD, today if left out), releaseNotes, tags {"commit": "4f2a9c1"}\n' +
        releaseCall(api, service, stage),
    },
    ...(stage === undefined
      ? []
      : [
          {
            id: 'plan' as const,
            title: 'Plan a release for a date (one call)',
            command:
              stageNames +
              releaseCall(api, service, stage, { date: 'YYYY-MM-DD', kind: 'planned' }),
          },
        ]),
    {
      id: 'list',
      title: 'List versions (gives VERSION_ID)',
      command: curl('GET', `${api}/services/${serviceId}/versions`),
    },
    {
      id: 'add',
      title: 'Add a version',
      command: curl('PUT', add, [json], body('{"releaseNotes": "First release"}')),
    },
    {
      id: 'update',
      title: 'Update notes or tags',
      command: curl(
        'PUT',
        add,
        [json],
        body('{"releaseNotes": "Fixed the login", "tags": {"build": "42"}}'),
      ),
    },
    { id: 'get', title: 'Get one version', command: curl('GET', one).replace('curl', 'curl -i') },
    {
      id: 'release',
      title: 'Record a release on a stage',
      command: `# STAGE_ID is one of:\n${stageList}\n${curl(
        'POST',
        `${one}/stage-events`,
        [json, `"Idempotency-Key: $(uuidgen)"`],
        body('{"stageId": "STAGE_ID", "kind": "released"}'),
      )}`,
    },
    {
      id: 'sbom',
      title: 'Upload an SBOM (CycloneDX)',
      command: curl(
        'POST',
        `${one}/sboms`,
        [`'Content-Type: application/vnd.cyclonedx+json'`],
        '--data-binary @bom.json',
      ),
    },
    { id: 'archive', title: 'Delete (archive) a version', command: change('{"archived": true}') },
    { id: 'restore', title: 'Restore an archived version', command: change('{"archived": false}') },
  ];
}
