import type { ReleaseLink, ReleaseSummary } from '../../api/generated/types.gen';
import { formatDate } from '../../shared/dates';
import { type TagView, tagViews } from '../../shared/tags';
import {
  type Shown,
  type Step,
  linkDetail,
  nextDate,
  progressText,
  stageSteps,
  statusOf,
} from './release.logic';

/** One row of the releases table, ready to show. */
export interface ReleaseRow {
  id: string;
  projectId: string;
  serviceName: string;
  projectName: string;
  version: string;
  /** Service and version, as the release is named. */
  name: string;
  href: string;
  serviceHref: string;
  next: { date: string; detail: string } | null;
  steps: Step[];
  progress: string;
  upstream: string;
  downstream: string;
  /** The first upstream release at risk, and why. */
  risk: string;
  status: Shown;
  tags: TagView[];
}

function riskText(link: ReleaseLink, today: string): string {
  const { serviceName, version } = link.serviceVersion;
  const why = linkDetail(link, today);
  return why ? `${serviceName} ${version}: ${why}` : `${serviceName} ${version}`;
}

/** A count of a side; the server stops at 100 and says so. */
export function sideCount(count: number, truncated: boolean): string {
  return truncated && count >= 100 ? 'more than 100' : String(count);
}

export function rowOf(r: ReleaseSummary, today: string): ReleaseRow {
  const next = nextDate(r, today);
  const risk = r.firstRisk && riskText(r.firstRisk, today);
  return {
    id: r.serviceVersionId,
    projectId: r.projectId,
    serviceName: r.serviceName,
    projectName: r.projectName,
    version: r.version,
    name: `${r.serviceName} ${r.version}`,
    href: `/projects/${r.projectId}/versions/${r.serviceVersionId}`,
    serviceHref: `/projects/${r.projectId}/services/${r.serviceId}`,
    next: next && { date: formatDate(next.date), detail: next.detail },
    steps: stageSteps(r.stages, today),
    progress: progressText(r.stages),
    upstream: `${sideCount(r.upstreamCount, r.linksTruncated)} upstream`,
    downstream: `${sideCount(r.downstreamCount, r.linksTruncated)} downstream`,
    risk: risk ?? '',
    status: statusOf(r),
    tags: tagViews(r.tags),
  };
}
