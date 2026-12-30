import { describe, expect, it } from 'vitest';
import { newBuild } from '../src/shared/self-update';

const A = '0123456789abcdef';
const B = 'fedcba9876543210';

describe('an extension added by hand follows its folder', () => {
  it('reloads for another build', () => {
    expect(newBuild(A, `${B}\n`, undefined)).toBe(B);
  });
  it('stays with its own build', () => {
    expect(newBuild(A, `${A}\n`, undefined)).toBeUndefined();
  });
  it('does not reload for the same build twice', () => {
    expect(newBuild(A, B, B)).toBeUndefined();
    expect(newBuild(A, B, A)).toBe(B);
  });
  it('ignores a missing or damaged file', () => {
    for (const text of [undefined, '', '<html>', 'xyz']) expect(newBuild(A, text, undefined)).toBeUndefined();
  });
});
