/** The guided tour through the setup of a project (REQ-NAV-005). */

export type StepId =
  'project' | 'stages' | 'services' | 'sprints' | 'train' | 'version' | 'release';

/** How the tour reads what exists. Counts are enough where it needs no ID. */
export interface TourReads {
  stages(project: string): Promise<number>;
  services(project: string): Promise<{ id: string }[]>;
  sprints(project: string): Promise<number>;
  trains(project: string): Promise<number>;
  versions(service: string): Promise<{ id: string }[]>;
  released(project: string): Promise<boolean>;
}

export interface Progress {
  projectId?: string;
  serviceId?: string;
  versionId?: string;
  done: ReadonlySet<StepId>;
}

export interface TourStep {
  id: StepId;
  title: string;
  text: string;
  /** What the step points at on its page. */
  target: string;
  /** `null` until the steps it needs are done. */
  href: string | null;
  done: boolean;
}

/** Services whose versions are read. */
const VERSION_SERVICES = 5;

export async function readProgress(
  project: string | undefined,
  reads: TourReads,
): Promise<Progress> {
  if (!project) return { done: new Set() };
  // A part that cannot be read stays open; the page of the step says why.
  const or = <T>(read: Promise<T>, fallback: T) => read.catch(() => fallback);
  const [stages, services, sprints, trains, released] = await Promise.all([
    or(reads.stages(project), 0),
    or(reads.services(project), []),
    or(reads.sprints(project), 0),
    or(reads.trains(project), 0),
    or(reads.released(project), false),
  ]);
  let serviceId: string | undefined;
  let versionId: string | undefined;
  for (const service of services.slice(0, VERSION_SERVICES)) {
    versionId = (await or(reads.versions(service.id), []))[0]?.id;
    serviceId = versionId ? service.id : serviceId;
    if (versionId) break;
  }
  const done = new Set<StepId>(['project']);
  const found: [StepId, unknown][] = [
    ['stages', stages],
    ['services', services.length],
    ['sprints', sprints],
    ['train', trains],
    ['version', versionId],
    ['release', released],
  ];
  for (const [id, value] of found) if (value) done.add(id);
  return { projectId: project, serviceId: serviceId ?? services[0]?.id, versionId, done };
}

export function tourSteps({ projectId, serviceId, versionId, done }: Progress): TourStep[] {
  const project = projectId ? `/projects/${projectId}` : null;
  const step = (
    id: StepId,
    title: string,
    text: string,
    target: string,
    href: string | null,
  ): TourStep => ({ id, title, text, target, href, done: done.has(id) });
  return [
    step(
      'project',
      'Project',
      'A project holds your stages, services and releases. Create one with “Create project”, or select one at the top.',
      '[data-testid="create-project"]',
      '/projects?new=1',
    ),
    step(
      'stages',
      'Stages',
      'Stages are the environments a version passes, such as dev, qa and prod. Add them with “Add stage”.',
      '[data-testid="add-stage"]',
      project,
    ),
    step(
      'services',
      'Services',
      'A service is something you version and release. Add one with “New service”.',
      '[data-testid="create-service"]',
      project,
    ),
    step(
      'sprints',
      'Sprints',
      'Set the first sprint and its length. The calendar and the dashboard number the weeks from it.',
      'app-sprint-settings',
      project,
    ),
    step(
      'train',
      'Release train',
      'A release train is a planned release with its stage dates. Create one with “New train”.',
      '[data-testid="create-train"]',
      project && `${project}/trains`,
    ),
    step(
      'version',
      'Version',
      'Add a version of a service with “New version”. A pipeline can do this too: see the curl snippets on the service page.',
      '[data-testid="new-version"]',
      project && serviceId ? `${project}/services/${serviceId}/versions` : null,
    ),
    step(
      'release',
      'First release',
      'Record that the version was released to a stage with “Record event”.',
      '[data-testid="record-event"]',
      project && versionId ? `${project}/versions/${versionId}` : null,
    ),
  ];
}

/** The first step still to do; the last one when all are done. */
export function firstOpen(steps: readonly TourStep[]): number {
  const open = steps.findIndex((s) => !s.done);
  return open < 0 ? steps.length - 1 : open;
}
