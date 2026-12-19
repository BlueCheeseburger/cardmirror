// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';

beforeEach(() => {
  vi.resetModules();
  const m = new Map<string, string>();
  vi.stubGlobal('sessionStorage', { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) });
});

describe('one app per window', () => {
  it('the first start goes ahead; a second stops and reloads the window once', async () => {
    const { claimSingleBoot } = await import('../../src/editor/single-boot.js');
    const reload = vi.fn();
    expect(() => claimSingleBoot(reload)).not.toThrow();
    expect(reload).not.toHaveBeenCalled();
    expect(() => claimSingleBoot(reload)).toThrow(/already started/);
    expect(() => claimSingleBoot(reload)).toThrow(/already started/);
    expect(reload).toHaveBeenCalledTimes(1);
  });
});
