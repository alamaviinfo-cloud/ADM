import { beforeEach, describe, expect, it, vi } from 'vitest';

const tabs = new Map<number, Partial<chrome.tabs.Tab>>();
const put = vi.fn(async (_: unknown) => [{ frameId: 0, documentId: 'doc' }]);
const opened = vi.fn();
vi.stubGlobal('chrome', {
  runtime: { getManifest: () => ({ version: '1' }), sendMessage: async () => undefined },
  storage: { local: { get: async () => ({}), set: async () => {} }, onChanged: { addListener: () => {} } },
  scripting: { executeScript: put },
  tabs: {
    get: async (id: number) => {
      const tab = tabs.get(id);
      if (!tab) throw new Error('no tab');
      return tab;
    },
    create: async (o: { url: string }) => {
      opened(o);
      tabs.set(50, { id: 50, url: o.url, status: 'complete', incognito: false });
      return tabs.get(50);
    },
    onRemoved: { addListener: () => {} },
  },
});

const { native } = await import('../src/background/native');
const { addSource, hasSource, lookAtSite, showResults, startSource, teachSite } = await import('../src/background/source');
const { failure, offerFace } = await import('../src/content/source-card');

const AT = 'https://kitab.example/?s=tarix';
const offer = { draft: 'd1', source: { name: 'kitab.example', hosts: ['kitab.example'] }, examples: ['a'], at: AT, files: true, local: false, again: false };
const asked: Array<Record<string, unknown>> = [];

/** The card in this tab, or whoever pretends to be it. */
const by = (id: number, more = {}) => ({ tab: { id } as chrome.tabs.Tab, frameId: 0, documentId: 'doc', ...more });

describe('a site as a source', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    asked.length = 0;
    tabs.clear();
    tabs.set(1, { id: 1, url: 'https://kitab.example/', incognito: false, index: 3, windowId: 9 });
    tabs.set(2, { id: 2, url: 'https://kitab.example/', incognito: true });
    tabs.set(3, { id: 3, url: 'chrome://settings/', incognito: false });
    vi.spyOn(native, 'request').mockImplementation(async (msg) => {
      asked.push(msg as unknown as Record<string, unknown>);
      return { ok: true, step: 'found', offers: [offer], source: null } as never;
    });
  });

  it('leaves private windows and the browser’s own pages alone', async () => {
    for (const id of [2, 3, 99]) {
      await expect(startSource(id)).rejects.toThrow();
      expect(await hasSource(id)).toEqual({ source: null });
    }
    expect(put).not.toHaveBeenCalled();
    expect(asked).toEqual([]);
  });

  it('answers only a page where the button was pressed, about its own address', async () => {
    tabs.set(4, { id: 4, url: 'https://other.example/', incognito: false });
    await expect(lookAtSite(by(4), [], false)).rejects.toThrow();
    await expect(lookAtSite({}, [], false)).rejects.toThrow();
    await expect(addSource(by(4), 'd1')).rejects.toThrow();
    expect(asked).toEqual([]);
    await startSource(1);
    expect(put).toHaveBeenCalledTimes(2);
    await lookAtSite(by(1), Array.from({ length: 9 }, (_, n) => `https://kitab.example/?s${n}={query}`), false);
    expect(asked[0]).toMatchObject({ type: 'sourceLook', pageUrl: 'https://kitab.example/' });
    expect((asked[0]!.searches as string[]).length).toBe(5);
  });

  it('adds what was offered there, once, and names only the draft', async () => {
    await startSource(1);
    await lookAtSite(by(1), [], false);
    await expect(addSource(by(1), 'made-up')).rejects.toThrow();
    await addSource(by(1), 'd1');
    expect(asked.at(-1)).toEqual({ type: 'sourceAdd', draft: 'd1' });
    await expect(addSource(by(1), 'd1')).rejects.toThrow();
  });

  it('opens the page of results to click on, and stays when it is open already', async () => {
    await startSource(1);
    await lookAtSite(by(1), [], false);
    expect(await showResults(by(1))).toEqual({ ok: true, here: false });
    expect(opened).toHaveBeenCalledWith(expect.objectContaining({ url: AT, openerTabId: 1, index: 4 }));
    await teachSite(by(50), 'https://kitab.example/w/1', []);
    expect(asked.at(-1)).toMatchObject({ type: 'sourceTeach', pageUrl: AT, link: 'https://kitab.example/w/1' });
    expect(await showResults(by(50))).toEqual({ ok: true, here: true });
    expect(opened).toHaveBeenCalledTimes(1);
  });

  it('is over when the tab shows another page, and is no business of its frames', async () => {
    await startSource(1);
    await expect(lookAtSite(by(1, { frameId: 7 }), [], false)).rejects.toThrow();
    await expect(lookAtSite(by(1, { documentId: 'next' }), [], false)).rejects.toThrow();
    await lookAtSite(by(1), [], false);
    await expect(addSource(by(1, { frameId: 7 }), 'd1')).rejects.toThrow();
    // A browser that doesn't name its documents: the address tells.
    tabs.set(1, { id: 1, url: 'https://other.example/', incognito: false, index: 3, windowId: 9 });
    await expect(addSource(by(1, { documentId: undefined }), 'd1')).rejects.toThrow();
    expect(asked.map((m) => m.type)).toEqual(['sourceLook']);
  });

  it('keeps to one page when that was asked for', async () => {
    await startSource(1);
    await lookAtSite(by(1), [], true);
    await teachSite(by(1), 'https://kitab.example/w/1', []);
    expect(asked.at(-1)).toMatchObject({ pageOnly: true });
  });
});

describe('the card', () => {
  it('always names where the words go', () => {
    expect(offerFace(offer).note).toContain('kitab.example');
    expect(offerFace({ ...offer, local: true }).note).not.toContain('kitab.example');
    expect(offerFace({ ...offer, files: false }).more).toBeTruthy();
    expect(offerFace({ ...offer, again: true }).buttons![0]![1]).toBe('Replace');
  });

  it('offers no wrong list to correct where the browser searches', () => {
    expect(offerFace(offer, 'closed').buttons!.map(([act]) => act)).toEqual(['add']);
  });

  it('says why not, in words', () => {
    for (const code of ['source-closed', 'source-busy', 'source-home', 'source-silent', 'source-missing', 'unknown_tab']) {
      expect(failure({ code, error: code }).title).not.toContain('source-');
    }
    expect(failure(undefined).buttons).toBeTruthy();
    // The app's own English isn't for the user.
    expect(failure({ code: 'bad_request', error: 'too many sources' }).title).toBe('ADM couldn’t do that');
    expect(failure({ code: 'source-draft' })).toEqual(failure({ code: 'unknown_tab' }));
  });
});
