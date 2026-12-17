import { DEPENDENCIES_API, provideDependenciesApi } from '../../api/dependencies-api';
import { SCHEDULE_API, provideScheduleApi } from '../../api/schedule-api';
import type {
  DependencyLike,
  ExploreData,
  MilestoneLike,
  TrainLike,
  VersionLike,
} from './explore.logic';

export { DEPENDENCIES_API, SCHEDULE_API, provideDependenciesApi, provideScheduleApi };

/** Releases whose services are read, and service versions whose dependencies are read, per load. */
const MAX_RELEASES = 30;
const MAX_VERSIONS = 150;
const IN_FLIGHT = 6;

async function each<T>(items: T[], work: (item: T) => Promise<void>): Promise<void> {
  for (let i = 0; i < items.length; i += IN_FLIGHT) {
    await Promise.all(items.slice(i, i + IN_FLIGHT).map(work));
  }
}

/** The releases of a range with their services, and the dependencies below those, breadth first. */
export async function loadExplore(
  range: { from: string; to: string },
  api: {
    timeline(
      from: string,
      to: string,
      includeArchived: boolean,
    ): Promise<{
      items: { train: TrainLike; milestones?: MilestoneLike[] }[];
      truncated: boolean;
    }>;
    members(trainId: string): Promise<VersionLike[]>;
  },
  list: (versionId: string) => Promise<DependencyLike[]>,
): Promise<{ data: ExploreData; truncated: boolean }> {
  const timeline = await api.timeline(range.from, range.to, false);
  const items = timeline.items.slice(0, MAX_RELEASES);
  const trains = items.map((t) => t.train);
  let truncated = timeline.truncated || timeline.items.length > MAX_RELEASES;

  const members = new Map<string, VersionLike[]>();
  await each(trains, async (t) => {
    members.set(t.id, await api.members(t.id));
  });
  const releases = items.map(({ train, milestones }) => ({
    train,
    milestones,
    members: members.get(train.id) ?? [],
  }));

  const dependencies = new Map<string, DependencyLike[]>();
  let level = [...new Set(releases.flatMap((r) => r.members.map((m) => m.id)))];
  while (level.length > 0) {
    const room = MAX_VERSIONS - dependencies.size;
    if (level.length > room) truncated = true;
    const batch = level.slice(0, room);
    await each(batch, async (id) => {
      dependencies.set(id, await list(id));
    });
    level = [
      ...new Set(
        batch.flatMap((id) =>
          (dependencies.get(id) ?? []).flatMap((d) =>
            d.target.kind === 'serviceVersion' && !dependencies.has(d.target.serviceVersionId)
              ? [d.target.serviceVersionId]
              : [],
          ),
        ),
      ),
    ];
    if (dependencies.size >= MAX_VERSIONS) {
      truncated ||= level.length > 0;
      break;
    }
  }

  return { data: { releases, dependencies, children: new Map() }, truncated };
}
