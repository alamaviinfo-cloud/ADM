import { describe, expect, it } from 'vitest';
import { dropStateOf } from '../src/content/drop-state';
import { liquidTransform } from '../src/shared/drop';
import { inside, isClick } from '../src/shared/lasso';
import type { DownloadBrief } from '../src/shared/protocol';
import { activeSettings, normalizeState, withSite } from '../src/shared/settings';
import { clock } from '../src/shared/time';

const dl = (over: Partial<DownloadBrief>): DownloadBrief => ({
  id: 'a', fileName: 'a.mp4', status: 'downloading', percent: 40, downloaded: 4, size: 10, speed: 1, etaSeconds: 6, exists: false, ...over,
});

describe('the drop', () => {
  it('fills with the download, and tells one just made from one that was there before', () => {
    expect(dropStateOf([])).toEqual({ kind: 'ready', level: 0 });
    expect(dropStateOf([{ mine: false, download: undefined }]).kind).toBe('ready');
    expect(dropStateOf([{ mine: true, download: dl({}) }])).toEqual({ kind: 'running', level: 0.4, id: 'a' });
    expect(dropStateOf([{ mine: true, download: dl({ status: 'paused' }) }])).toMatchObject({ kind: 'waiting', level: 0.4 });
    expect(dropStateOf([{ mine: true, download: dl({ status: 'completed', percent: 100, exists: true }) }])).toMatchObject({ kind: 'finished', level: 1 });
    expect(dropStateOf([{ mine: false, download: dl({ status: 'completed', percent: 100, exists: true }) }]).kind).toBe('have');
  });

  it('offers a file that was deleted, or that failed, again', () => {
    expect(dropStateOf([{ mine: false, download: dl({ status: 'completed', exists: false }) }]).kind).toBe('ready');
    expect(dropStateOf([{ mine: true, download: dl({ status: 'failed' }) }]).kind).toBe('ready');
  });

  it('takes a part of the video for the video only right after it was asked for here', () => {
    const part = dl({ status: 'completed', exists: true, part: true });
    expect(dropStateOf([{ mine: false, download: part }]).kind).toBe('ready');
    expect(dropStateOf([{ mine: true, download: part }]).kind).toBe('finished');
  });

  it('shows the one that moves', () => {
    const done = { mine: false, download: dl({ id: 'old', status: 'completed', exists: true }) };
    expect(dropStateOf([done, { mine: true, download: dl({ id: 'new', percent: null }) }])).toEqual({ kind: 'running', level: 0, id: 'new' });
  });

  it('keeps the liquid inside the glass whatever the level', () => {
    expect(liquidTransform(0)).toBe('translate(0.0px, 100.0px)');
    expect(liquidTransform(5)).toBe(liquidTransform(1));
    expect(liquidTransform(NaN)).toBe(liquidTransform(0));
  });

  it('writes times', () => {
    expect([clock(7), clock(83), clock(3723)]).toEqual(['0:07', '1:23', '1:02:03']);
  });
});

describe('the lasso', () => {
  const line = [{ x: 0, y: 0 }, { x: 100, y: 0 }, { x: 100, y: 100 }, { x: 50, y: 40 }, { x: 0, y: 100 }];
  it('holds what the line goes around, not what it bends away from', () => {
    expect(inside({ x: 20, y: 20 }, line)).toBe(true);
    expect(inside({ x: 50, y: 90 }, line)).toBe(false);
    expect(inside({ x: 150, y: 20 }, line)).toBe(false);
  });
  it('takes a shaky click for a click', () => {
    expect(isClick([{ x: 10, y: 10 }, { x: 13, y: 9 }])).toBe(true);
    expect(isClick(line)).toBe(false);
  });
});

describe('sites switched off in the popup', () => {
  it('count as excluded without becoming the settings', () => {
    const st = normalizeState({ settings: { excludedSites: ['a.test'] }, offSites: withSite(undefined, 'b.test', false) });
    expect(activeSettings(st).excludedSites).toEqual(['a.test', 'b.test']);
    expect(st.settings.excludedSites).toEqual(['a.test']);
    expect(withSite(st.offSites, 'b.test', true)).toEqual([]);
  });
});
