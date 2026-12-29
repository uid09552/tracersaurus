/** What the menu of a release row offers (REQ-REL-011). */
import type { MenuItem } from '../dashboard/context-menu';

/** A viewer gets only the items that open or copy something. */
export function releaseMenu(canWrite: boolean): MenuItem[] {
  const item = (group: string, id: string, label: string) => ({ group, id, label });
  const version = [
    item('Version', 'open-version', 'Open version'),
    item('Version', 'dependencies', 'Show dependencies'),
    item('Version', 'copy-link', 'Copy link to version'),
  ];
  const service = [item('Service', 'open-service', 'Open service')];
  if (canWrite) {
    version.push(
      item('Version', 'stage-event', 'Plan or release a stage…'),
      item('Version', 'version-tags', 'Edit version tags…'),
      item('Version', 'withdraw', 'Withdraw version…'),
    );
    service.push(
      item('Service', 'new-release', 'New release of this service…'),
      item('Service', 'service-tags', 'Edit service tags…'),
      item('Service', 'service-description', 'Edit service description…'),
      item('Service', 'archive-service', 'Archive service…'),
    );
  }
  return [...version, ...service];
}

/** The stage the form starts with: the next planned one, else the first that is not done. */
export function defaultStage(
  stages: readonly { stageId: string; state: string; rolledBackAt?: string }[],
  next?: string,
): string {
  const open = stages.find(
    (s) => s.rolledBackAt || (s.state !== 'released' && s.state !== 'skipped'),
  );
  return next ?? open?.stageId ?? stages.at(-1)?.stageId ?? '';
}
