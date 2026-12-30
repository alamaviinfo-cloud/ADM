import { beforeEach, describe, expect, it, vi } from "vitest";

const screen = vi.fn();
vi.mock("./api", () => ({ inTauri: true, api: { addonScreen: (id: string, s: string, state: unknown) => screen(id, s, state), addons: async () => [], hubSources: async () => [], addonInstall: async () => ({}), addonSet: async () => {}, addonRemove: async () => {} } }));

import type { AddonOffer } from "./api";
import { put, removeAddon, switchAddon, useAddons } from "./addons";
import { again, back, lay, openPage, turnTo, usePage } from "./addonPage";

const say = (text: string) => [{ type: "text", text }];
/** An answer that comes when it is told to. */
const later = () => {
  let done!: (v: unknown) => void;
  let fail!: (e: unknown) => void;
  const answer = new Promise((ok, no) => ([done, fail] = [ok, no]));
  screen.mockReturnValueOnce(answer);
  return { done, fail };
};
const page = () => usePage.getState();

beforeEach(async () => {
  screen.mockReset();
  screen.mockImplementation(async (_id, s, state) => say(`${s} ${JSON.stringify(state)}`));
  usePage.setState(usePage.getInitialState(), true);
  await openPage("maps", "new");
});

describe("a page of an add-on", () => {
  it("lays a change over its state and asks anew", async () => {
    await lay({ words: "ev" });
    await lay({ page: 2 });
    expect(page().state).toEqual({ words: "ev", page: 2 });
    expect(screen).toHaveBeenLastCalledWith("maps", "new", { words: "ev", page: 2 });
    expect(page().parts).toEqual(say('new {"words":"ev","page":2}'));
  });

  it("drops an answer that comes too late", async () => {
    const slow = later();
    const first = lay({ words: "eski" });
    await lay({ words: "yeni" });
    slow.done(say("eski"));
    await first;
    expect(page().parts).toEqual(say('new {"words":"yeni"}'));
    const bad = later();
    const second = lay({ words: "x" });
    await back();
    bad.fail("addon-stopped");
    await second;
    expect(page().wrong).toBeNull();
    expect(page().busy).toBe(false);
  });

  it("goes back the way it came", async () => {
    await lay({ room: 1 });
    await lay({ page: 2 });
    await turnTo("old");
    expect(page()).toMatchObject({ screen: "old", state: {} });
    screen.mockClear();
    await back();
    // What was there is still known.
    expect(screen).not.toHaveBeenCalled();
    expect(page().parts).toEqual(say('new {"room":1,"page":2}'));
    expect(page()).toMatchObject({ screen: "new", state: { room: 1, page: 2 } });
    await back();
    await back();
    expect(page().state).toEqual({});
    expect(page().past).toEqual([]);
    await back();
    expect(page().state).toEqual({});
  });

  it("keeps what is there while it looks, and says what went wrong", async () => {
    const slow = later();
    const asked = lay({ page: 2 });
    expect(page()).toMatchObject({ busy: true, parts: say("new {}") });
    slow.fail("addon-failed: x (main.js:1)");
    await asked;
    expect(page().wrong?.body).toBe("x (main.js:1)");
    expect(page().busy).toBe(false);
    await again();
    expect(page().wrong).toBeNull();
    expect(page().parts).toEqual(say('new {"page":2}'));
  });

  it("does not remember the wrong things behind a mistake", async () => {
    screen.mockRejectedValueOnce("addon-slow");
    await lay({ words: "x" });
    await turnTo("old");
    screen.mockClear();
    await back();
    expect(screen).toHaveBeenCalledWith("maps", "new", { words: "x" });
    expect(page().parts).toEqual(say('new {"words":"x"}'));
  });

  it("is forgotten when its add-on changes, is switched off or goes", async () => {
    const changes = [
      async () => {
        useAddons.setState({ offer: { draft: "d", addon: { id: "maps" }, replaces: null } as unknown as AddonOffer });
        await put();
      },
      () => switchAddon("maps", false),
      () => removeAddon("maps"),
    ];
    for (const change of changes) {
      await openPage("maps", "new");
      await lay({ words: "secret" });
      await change();
      expect(page()).toMatchObject({ addon: "", state: {}, parts: null });
    }
    await openPage("letters", "all");
    await removeAddon("maps");
    expect(page().addon).toBe("letters");
  });

  it("stays where it was when it is opened again, and starts anew for another add-on", async () => {
    await lay({ room: 1 });
    screen.mockClear();
    await openPage("maps", "new");
    expect(screen).not.toHaveBeenCalled();
    expect(page().state).toEqual({ room: 1 });
    await openPage("letters", "all");
    expect(page()).toMatchObject({ addon: "letters", state: {}, past: [] });
    expect(page().parts).toEqual(say("all {}"));
  });
});
