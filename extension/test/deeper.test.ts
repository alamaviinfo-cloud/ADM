import { describe, expect, it } from 'vitest';
import { type Found, type ReadPage, linksToRead, readOn } from '../src/popup/deeper';
import type { PageLinks } from '../src/shared/read-links';

const O = 'https://site.example';
const list = (n: number): PageLinks => ({ url: `${O}/books`, title: 'Books', data: [], links: Array.from({ length: n }, (_, i) => ({ url: `${O}/b${i}/`, text: `Book ${i}` })) });
const book: ReadPage = async (url) => ({ url, title: 'x', data: [], links: [{ url: `${url}file${/b(\d+)/.exec(url)![1]}.pdf`, text: '', thumb: `${O}/dl.png` }] });
const go = () => new AbortController();

describe('the books behind the links', () => {
  it('come with the titles the list gave them, from every page', async () => {
    let told = 0;
    const f = await readOn(list(9), undefined, book, () => told++, go().signal);
    expect(f.works.map((w) => w.title).sort()).toEqual(Array.from({ length: 9 }, (_, i) => `Book ${i}`));
    expect(f).toMatchObject({ page: `${O}/books`, total: 9 });
    expect(told).toBeGreaterThanOrEqual(9);
  });

  it('are read a few at a time', async () => {
    let now = 0;
    let most = 0;
    await readOn(list(20), undefined, async (u) => {
      most = Math.max(most, ++now);
      await new Promise((r) => setTimeout(r, 1));
      now--;
      return book(u);
    }, () => {}, go().signal);
    expect(most).toBe(4);
  });

  it('are not asked for again and again from a site that refuses', async () => {
    let asked = 0;
    const f = await readOn(list(40), undefined, async () => (asked++, 'refused'), () => {}, go().signal);
    expect(f.refused).toBe(true);
    expect(asked).toBeLessThanOrEqual(7);
  });

  it('go on where they stopped, and a page that fails is no end', async () => {
    const stop = go();
    let kept: Found | undefined;
    await readOn(list(12), undefined, book, (f) => {
      kept = structuredClone(f);
      if (f.read.length >= 5) stop.abort();
    }, stop.signal);
    const left = linksToRead(list(12), kept).length;
    expect(left).toBeGreaterThan(0);
    const again: string[] = [];
    const f = await readOn(list(12), kept, async (u) => {
      again.push(u);
      if (again.length === 1) throw new Error('no answer');
      return book(u);
    }, () => {}, go().signal);
    expect(again).toHaveLength(left);
    expect(f.works).toHaveLength(11);
  });

  it('are listed once when two links lead to one file', async () => {
    const same: ReadPage = async (url) => ({ url, title: 'x', data: [], links: [{ url: `${O}/one.epub`, text: '' }] });
    expect((await readOn(list(3), undefined, same, () => {}, go().signal)).works).toHaveLength(1);
  });
});
