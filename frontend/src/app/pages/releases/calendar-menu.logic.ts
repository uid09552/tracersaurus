/** What the calendar's context menu offers for the selected thing (REQ-SCH-013). */
import type { MenuItem } from '../dashboard/context-menu';

interface TrainRef {
  id: string;
  name: string;
  projectId: string;
  archived: boolean;
}

export type MenuTarget<
  T extends TrainRef = TrainRef,
  E extends { state: string; version: string; serviceName: string } = {
    state: string;
    version: string;
    serviceName: string;
  },
  M extends { state: string } = { state: string },
> =
  | { kind: 'day'; day: string; entries: number; trains: T[] }
  | { kind: 'train'; train: T }
  | { kind: 'entry'; entry: E; trains: T[] }
  | { kind: 'milestone'; milestone: M };

/** An empty list means: no menu of our own. A viewer gets only the items that open something. */
export function menuFor(target: MenuTarget, canWrite: boolean): MenuItem[] {
  const open: MenuItem[] = [];
  const write: MenuItem[] = [];
  switch (target.kind) {
    case 'day':
      if (target.entries > 0) open.push({ id: 'open-day', label: 'Open day' });
      write.push(
        { id: 'new-release', label: 'Add release…' },
        { id: 'new-train', label: 'New release train…' },
      );
      if (target.trains.length > 0) write.push({ id: 'new-milestone', label: 'Add milestone…' });
      break;
    case 'train':
      open.push(
        { id: 'panel', label: 'Show details' },
        { id: 'open-train', label: 'Open release train' },
      );
      if (target.train.archived) {
        write.push({ id: 'restore-train', label: 'Restore release train' });
      } else {
        write.push(
          { id: 'edit-train', label: 'Edit release train…' },
          { id: 'new-release', label: 'Add release…' },
          { id: 'new-milestone', label: 'Add milestone…' },
          { id: 'archive-train', label: 'Remove release train…' },
        );
      }
      break;
    case 'entry':
      open.push({ id: 'open-version', label: 'Open version' });
      if (target.entry.state !== 'released') {
        write.push({ id: 'mark-released', label: 'Mark as released…' });
      }
      write.push(
        { id: 'edit-event', label: 'Change date or state…' },
        { id: 'add-to-train', label: 'Add to release train…' },
        ...target.trains.map((t) => ({
          id: `remove-from:${t.id}`,
          label: `Remove from ${t.name}…`,
        })),
        { id: 'withdraw', label: 'Remove release…' },
      );
      break;
    case 'milestone':
      open.push({ id: 'open-train', label: 'Open release train' });
      if (target.milestone.state !== 'reached') {
        write.push({ id: 'reach-milestone', label: 'Mark as reached' });
      }
      write.push(
        { id: 'edit-milestone', label: 'Edit milestone…' },
        { id: 'delete-milestone', label: 'Delete milestone…' },
      );
  }
  return canWrite ? [...open, ...write] : open;
}
