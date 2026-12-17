import { PageOf, readAll } from './paging';

/** A list of `total` numbers served in pages of `size`, with the cursor being the offset. */
function serve(total: number, size: number) {
  const calls: (string | undefined)[] = [];
  const fetchPage = async (cursor?: string): Promise<PageOf<number>> => {
    calls.push(cursor);
    const at = cursor ? Number(cursor) : 0;
    const items = Array.from({ length: Math.min(size, total - at) }, (_, i) => at + i);
    return { items, nextCursor: at + size < total ? String(at + size) : undefined };
  };
  return { fetchPage, calls };
}

describe('readAll', () => {
  it('follows the cursor until the list ends', async () => {
    const { fetchPage, calls } = serve(1000, 200);
    const all = await readAll(fetchPage, 5000);
    expect(all.items).toHaveLength(1000);
    expect(all.cut).toBe(false);
    expect(calls).toEqual([undefined, '200', '400', '600', '800']);
  });

  it('keeps every row in order', async () => {
    const all = await readAll(serve(450, 200).fetchPage, 5000);
    expect(all.items).toEqual(Array.from({ length: 450 }, (_, i) => i));
  });

  it('stops at the cap and says the list was cut', async () => {
    const { fetchPage, calls } = serve(1000, 200);
    const all = await readAll(fetchPage, 400);
    expect(all.items).toHaveLength(400);
    expect(all.cut).toBe(true);
    expect(calls).toHaveLength(2);
  });

  it('is not cut when the list ends exactly at the cap', async () => {
    const all = await readAll(serve(400, 200).fetchPage, 400);
    expect(all.items).toHaveLength(400);
    expect(all.cut).toBe(false);
  });

  it('handles an empty list', async () => {
    const all = await readAll(serve(0, 200).fetchPage, 400);
    expect(all).toEqual({ items: [], cut: false });
  });
});
