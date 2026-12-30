import { describe, expect, it } from 'vitest';
import { type Machine, installerOf, machineOf, rightFile } from '../src/shared/right-file';

const release = (tag: string) =>
  ['App_1.0_aarch64.dmg', 'App_1.0_x64.dmg', 'App_1.0_x64-setup.exe', 'App_1.0_x64_en-US.msi', 'App_1.0_arm64-setup.exe', 'app_1.0_amd64.deb', 'App_1.0_amd64.AppImage', 'App_1.0_x64-setup.exe.sig', 'latest.json']
    .map((n) => `https://github.com/o/app/releases/download/${tag}/${n}`)
    .concat([`https://github.com/o/app/archive/refs/tags/${tag}.zip`]);
const pick = (urls: string[], m: Machine) => rightFile(urls, m)?.file.name;

describe('the right file', () => {
  it('is the one for this system and chip', () => {
    const urls = release('v1.0');
    expect(pick(urls, { system: 'mac', chip: 'arm' })).toBe('App_1.0_aarch64.dmg');
    expect(pick(urls, { system: 'mac', chip: 'x64' })).toBe('App_1.0_x64.dmg');
    expect(pick(urls, { system: 'windows', chip: 'x64' })).toBe('App_1.0_x64-setup.exe');
    expect(pick(urls, { system: 'windows', chip: 'arm' })).toBe('App_1.0_arm64-setup.exe');
    expect(pick(urls, { system: 'linux', chip: 'x64' })).toBe('App_1.0_amd64.AppImage');
    // Nothing of this page runs there.
    expect(pick(urls, { system: 'linux', chip: 'arm' })).toBeUndefined();
    expect(pick(urls, { system: 'android' })).toBeUndefined();
  });

  it('comes from the newest release, even when an older one fits better', () => {
    const urls = ['https://github.com/o/a/releases/download/v2/a-2-mac.zip', 'https://github.com/o/a/releases/download/v2/a-2-win.zip', ...release('v1.0')];
    expect(pick(urls, { system: 'mac', chip: 'arm' })).toBe('a-2-mac.zip');
    expect(rightFile(urls, { system: 'mac', chip: 'arm' })!.all).toHaveLength(2);
  });

  it('says when it cannot know the chip of a Mac', () => {
    expect(rightFile(release('v1'), { system: 'mac' })).toMatchObject({ unsure: true, file: { name: 'App_1.0_aarch64.dmg' } });
    expect(rightFile(release('v1'), { system: 'mac', chip: 'arm' })!.unsure).toBe(false);
  });

  it('stays away where there is nothing to choose between', () => {
    expect(rightFile(['https://a.test/x.dmg', 'https://a.test/y.dmg'], { system: 'mac' })).toBeUndefined();
    expect(rightFile(['https://a.test/photos.zip', 'https://a.test/songs.zip', 'https://a.test/setup.exe'], { system: 'windows' })).toBeUndefined();
  });

  it("reads OBS Studio's release", () => {
    const urls = ['macOS-Apple-dSYMs.tar.xz', 'macOS-Apple.dmg', 'macOS-Intel-dSYMs.tar.xz', 'macOS-Intel.dmg', 'Sources.tar.gz', 'Ubuntu-26.04-x86_64-dbsym.ddeb', 'Ubuntu-26.04-x86_64.deb', 'Windows-arm64-PDBs.zip', 'Windows-arm64.zip', 'Windows-x64-Installer.exe', 'Windows-x64-PDBs.zip', 'Windows-x64.zip']
      .map((n) => `https://github.com/obsproject/obs-studio/releases/download/33.0.3/OBS-Studio-33.0.3-${n}`);
    expect(rightFile(urls, { system: 'mac', chip: 'arm' })).toMatchObject({ file: { name: 'OBS-Studio-33.0.3-macOS-Apple.dmg' }, all: { length: 6 } });
    expect(pick(urls, { system: 'mac', chip: 'x64' })).toBe('OBS-Studio-33.0.3-macOS-Intel.dmg');
    expect(pick(urls, { system: 'windows', chip: 'x64' })).toBe('OBS-Studio-33.0.3-Windows-x64-Installer.exe');
    expect(pick(urls, { system: 'windows', chip: 'arm' })).toBe('OBS-Studio-33.0.3-Windows-arm64.zip');
  });

  it('reads names', () => {
    expect(installerOf('https://sourceforge.net/projects/a/files/a-1.0-win64.zip/download')).toMatchObject({ system: 'windows', chip: 'x64' });
    expect(installerOf('https://a.test/a-1.0-darwin-arm64.tar.gz')).toMatchObject({ system: 'mac', chip: 'arm' });
    expect(installerOf('https://a.test/a-linux-x86_64.tar.xz')).toMatchObject({ system: 'linux', chip: 'x64' });
    expect(installerOf('https://a.test/a-1.0-src-linux.tar.gz')).toBeUndefined();
    expect(installerOf('https://a.test/darwin-awards.zip')).toMatchObject({ system: 'mac' });
    expect(installerOf('https://a.test/twins.zip')).toBeUndefined();
    expect(installerOf('javascript:alert(1)//a.exe')).toBeUndefined();
  });

  it('knows the machine as far as the browser tells', () => {
    const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/140 Safari/537.36';
    expect(machineOf(mac)).toEqual({ system: 'mac' });
    expect(machineOf(mac, { platform: 'macOS', architecture: 'arm', bitness: '64' })).toEqual({ system: 'mac', chip: 'arm' });
    expect(machineOf('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toEqual({ system: 'windows', chip: 'x64' });
    expect(machineOf('Mozilla/5.0 (X11; Linux aarch64; rv:140.0) Firefox/140.0')).toEqual({ system: 'linux', chip: 'arm' });
    expect(machineOf('Mozilla/5.0 (Linux; Android 16; Pixel)')).toEqual({ system: 'android' });
    expect(machineOf('Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X)')).toBeUndefined();
  });
});
