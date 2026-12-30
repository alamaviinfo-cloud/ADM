import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { DownloadBrief } from '../src/shared/protocol';

const answers: Record<string, Partial<DownloadBrief>> = {};
const asked = vi.fn(async (urls: string[]) => Object.fromEntries(urls.filter((u) => answers[u]).map((u) => [u, answers[u]])));
vi.mock('../src/background/list', () => ({ known: asked }));

const download = vi.fn(async (_: { url: string; filename?: string }) => 7);
const sendMessage = vi.fn(async () => {});
let changed: (d: unknown) => void = () => {};
vi.stubGlobal('chrome', { downloads: { download, onChanged: { addListener: (f: typeof changed) => (changed = f) } }, tabs: { sendMessage } });

const request = vi.fn(async (_: unknown): Promise<Record<string, unknown>> => ({ ok: true, accepted: true }));
vi.mock('../src/background/native', () => ({ native: { request } }));
vi.mock('../src/background/context', () => ({ actionTimeout: () => 1, cookieHeaderFor: async () => '', userAgent: () => 'x', tabInfo: async () => undefined }));
vi.mock('../src/background/video', () => ({}));
vi.mock('../src/background/collect', () => ({}));
vi.mock('../src/background/freeze', () => ({}));

const { sendSingleLink } = await import('../src/background/menus');
const { initRefused, verdict, watch } = await import('../src/background/refused');
const U = 'https://books.example/a.pdf';
const brief = (over: Partial<DownloadBrief>): DownloadBrief => ({ id: '1', fileName: 'a.pdf', status: 'failed', percent: null, downloaded: 0, size: null, speed: null, etaSeconds: null, exists: false, ...over });

beforeEach(() => {
  vi.useFakeTimers({ now: 1_000_000 });
  for (const k of Object.keys(answers)) delete answers[k];
  vi.clearAllMocks();
  download.mockImplementation(async () => 7);
});

describe('what ADM says about a file', () => {
  it('is a refusal only when it was refused after it was sent', () => {
    expect(verdict(brief({ refusedAt: 100 }), 100, 200)).toBe('refused');
    expect(verdict(brief({ refusedAt: 99 }), 100, 200)).toBe('wait');
    expect(verdict(brief({}), 100, 200)).toBe('wait');
  });
  it('ends the watch once bytes come, or after a while', () => {
    expect(verdict(brief({ status: 'downloading', downloaded: 5 }), 0, 1)).toBe('done');
    expect(verdict(undefined, 0, 11 * 60_000)).toBe('done');
    expect(verdict(brief({ status: 'queued' }), 0, 11 * 60_000)).toBe('wait');
  });
});

describe('a refused file', () => {
  it('is downloaded by the browser once, under its name, and the page is told', async () => {
    watch([{ url: U, filename: 'Book.pdf', tabId: 3 }], Date.now());
    answers[U] = brief({ status: 'connecting' });
    await vi.advanceTimersByTimeAsync(5000);
    expect(download).not.toHaveBeenCalled();
    answers[U] = brief({ refusedAt: Date.now() });
    await vi.advanceTimersByTimeAsync(120_000);
    expect(download.mock.calls).toEqual([[{ url: U, filename: 'Book.pdf' }]]);
    expect(sendMessage).toHaveBeenCalledWith(3, { kind: 'browserTook', count: 1 }, { frameId: 0 });
    const n = asked.mock.calls.length;
    await vi.advanceTimersByTimeAsync(120_000);
    expect(asked).toHaveBeenCalledTimes(n);
  });
  it('takes the server’s name when the browser refuses ours', async () => {
    download.mockImplementationOnce(async () => Promise.reject(new Error('Invalid filename')));
    watch([{ url: U, filename: 'a:b.pdf' }], Date.now());
    answers[U] = brief({ refusedAt: Date.now() });
    await vi.advanceTimersByTimeAsync(3000);
    expect(download.mock.calls.at(-1)).toEqual([{ url: U }]);
  });
  it('is left alone when the browser is refused too', async () => {
    initRefused();
    watch([{ url: U, tabId: 3 }], Date.now());
    answers[U] = brief({ refusedAt: Date.now() });
    await vi.advanceTimersByTimeAsync(3000);
    changed({ id: 7, state: { current: 'interrupted' }, error: { current: 'SERVER_FORBIDDEN' } });
    expect(sendMessage).toHaveBeenLastCalledWith(3, { kind: 'browserRefused', name: 'a.pdf' }, { frameId: 0 });
    expect(download).toHaveBeenCalledTimes(1);
  });
  it('goes to the browser at once when ADM says so by itself, but not from a private window', async () => {
    request.mockImplementation(async () => ({ ok: true, accepted: false, reason: 'browserOnly' }));
    await sendSingleLink(U, undefined, { id: 3, incognito: true } as chrome.tabs.Tab, 'popup');
    expect(download).not.toHaveBeenCalled();
    await sendSingleLink(U, undefined, { id: 3, incognito: false } as chrome.tabs.Tab, 'popup', 'Book.pdf');
    expect(download.mock.calls).toEqual([[{ url: U, filename: 'Book.pdf' }]]);
  });
});
