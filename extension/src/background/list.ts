/** The app's list as the drop and the popup show it. An app that doesn't know it answers nothing. */
import type { RunningResult } from '../shared/messages';
import type { DownloadAction, DownloadBrief } from '../shared/protocol';
import { native } from './native';
import { getConnection, getState } from './state';

const TIMEOUT_MS = 2500;

const supported = async (): Promise<boolean> => !!(await getState()).features?.includes('downloads');

export async function running(): Promise<RunningResult> {
  const none: RunningResult = { supported: false, total: 0, speed: 0, downloads: [] };
  if (!(await supported())) return none;
  try {
    const r = await native.request({ type: 'downloads' }, { noLaunch: true, timeoutMs: TIMEOUT_MS });
    return { supported: true, total: r.total, speed: r.speed, downloads: r.downloads };
  } catch {
    return none;
  }
}

/** Never starts the app, and doesn't ask while it's known to be away: hovering a video asks. */
export async function known(urls: string[]): Promise<Record<string, DownloadBrief>> {
  if (!urls.length || getConnection().state !== 'connected' || !(await supported())) return {};
  try {
    return (await native.request({ type: 'known', urls: urls.slice(0, 32) }, { noLaunch: true, timeoutMs: TIMEOUT_MS })).known ?? {};
  } catch {
    return {};
  }
}

export async function control(id: string, action: DownloadAction): Promise<void> {
  await native.request({ type: 'downloadAction', downloadId: id, action }, { noLaunch: true, timeoutMs: TIMEOUT_MS });
}
