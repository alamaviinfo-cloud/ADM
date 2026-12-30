import { afterEach, describe, expect, it } from 'vitest';
import { thingsOf, totalOf } from '../src/popup/things';
import { setLanguage } from '../src/shared/i18n';
import type { MediaItem } from '../src/shared/media';

const item = (url: string, over: Partial<MediaItem> = {}): MediaItem =>
  ({ key: url, url, name: url.split('/').pop()!, kind: 'video', streamKind: 'direct', firstSeen: 1, lastSeen: 1, ...over }) as MediaItem;
const none = { images: [], videos: [] };
const base = { media: [], content: none, videoSites: ['youtube.com'], chosen: new Map<string, string>() };

describe("the popup's grid", () => {
  afterEach(() => setLanguage('en'));

  it('lists the page video of a site the app reads, whose streams are not listed', () => {
    const things = thingsOf({ ...base, tabUrl: 'https://www.youtube.com/watch?v=abcdefghijk&t=9', tabTitle: 'A talk', content: { images: [], videos: [{ duration: 83 }] } });
    expect(things).toHaveLength(1);
    expect(things[0]).toMatchObject({ id: 'page', name: 'A talk', labels: ['Best quality', '1:23'], pick: { page: true, url: 'https://www.youtube.com/watch?v=abcdefghijk' } });
    expect(thingsOf({ ...base, tabUrl: 'https://www.youtube.com/' })).toHaveLength(0);
  });

  it('puts streams before pictures, each with what is known of it', () => {
    const things = thingsOf({
      ...base,
      media: [item('https://a.test/clip.mp4', { size: 2048 }), item('https://a.test/song.mp3', { kind: 'audio' })],
      content: {
        images: [{ url: 'https://a.test/big%20one.jpg', thumb: 'https://a.test/t.jpg', width: 1200, height: 800 }],
        videos: [{ src: 'https://a.test/clip.mp4', poster: 'https://a.test/p.jpg', duration: 60 }],
      },
    });
    expect(things.map((x) => x.kind).sort()).toEqual(['audio', 'image', 'video']);
    expect(things.find((x) => x.kind === 'video')).toMatchObject({ thumb: 'https://a.test/p.jpg', labels: ['1:00', '2.0 KB'] });
    expect(things.at(-1)).toMatchObject({ kind: 'image', name: 'big one.jpg', labels: ['1200×800'] });
  });

  it('adds up sizes only when it knows all of them', () => {
    const things = thingsOf({ ...base, media: [item('https://a.test/clip.mp4', { size: 1000 })], content: { images: [{ url: 'https://a.test/a.jpg', thumb: '', width: 1, height: 1 }], videos: [] } });
    expect(totalOf(things, {})).toBeUndefined();
    expect(totalOf(things, { 'https://a.test/a.jpg': 0 })).toBeUndefined();
    expect(totalOf(things, { 'https://a.test/a.jpg': 500 })).toBe(1500);
  });
});
