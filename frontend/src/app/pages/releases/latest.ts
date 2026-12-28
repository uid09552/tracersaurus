/**
 * Answers can arrive out of order. `take()` marks the newest request; its answer may only be
 * written while the returned check is true.
 */
export class Latest {
  private number = 0;

  take(): () => boolean {
    const mine = ++this.number;
    return () => mine === this.number;
  }
}
