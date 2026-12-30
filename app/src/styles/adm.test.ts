import { describe, expect, it } from "vitest";

// Vitest stubs CSS imports, so read the stylesheet from disk (the app has no Node typings).
declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const css = process.getBuiltinModule("node:fs").readFileSync(new URL("./adm.css", import.meta.url), "utf8");
const main = process.getBuiltinModule("node:fs").readFileSync(new URL("../main.tsx", import.meta.url), "utf8");

const vars = (selector: string) => {
  const start = css.indexOf(`\n${selector} {`);
  if (start < 0) throw new Error(`no rule for ${selector}`);
  const body = css.slice(start, css.indexOf("\n}", start));
  return Object.fromEntries([...body.matchAll(/(--[\w-]+):\s*(#[0-9a-f]{6})\b/gi)].map((m) => [m[1]!, m[2]!]));
};
const lum = (hex: string) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0]! + 0.7152 * c[1]! + 0.0722 * c[2]!;
};
const contrast = (a: string, b: string) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p) as [number, number];
  return (x + 0.05) / (y + 0.05);
};

describe("the plain look", () => {
  it("loads after Prism's own styles, so it can sit on top of them", () => {
    const imports = [...main.matchAll(/import "\.\/(?:design|styles)\/([\w-]+\.css)"/g)].map((m) => m[1]);
    expect(imports.at(-1)).toBe("adm.css");
  });

  it("keeps text readable on every ground, light and dark", () => {
    for (const theme of ["light", "dark"]) {
      const v = vars(`[data-theme="${theme}"]`);
      for (const ground of ["--bg-canvas", "--side-bg", "--card-bg"]) {
        for (const text of ["--text-primary", "--text-secondary", "--text-tertiary"]) {
          expect(contrast(v[text]!, v[ground]!), `${theme}: ${text} on ${ground}`).toBeGreaterThanOrEqual(4.5);
        }
      }
    }
  });

  it("blurs nothing and puts no picture behind the content", () => {
    expect(css).not.toMatch(/backdrop-filter:\s*blur/);
    expect(css).toMatch(/--bg-ambient: none/);
  });

  it("moves only when something happens: nothing in it loops", () => {
    expect(css).not.toMatch(/\binfinite\b/);
  });

  it("lets the window be moved by every empty spot of its top rows and side columns", () => {
    const read = (file: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
    for (const [file, name] of [["views/Toolbar.tsx", "toolbar"], ["views/TitleRow.tsx", "titlerow"], ["views/TitleRow.tsx", "filterrow"], ["views/ActivityPanel.tsx", "activity"], ["views/HubView.tsx", "titlerow"], ["views/HubView.tsx", "filterrow"], ["views/Sidebar.tsx", "sidebar glass"]] as const) {
      expect(read(file), `${file}: ${name}`).toMatch(new RegExp(`className="${name}"[^>]*data-tauri-drag-region="deep"`));
    }
    expect(read("components/WindowFrame.tsx")).toMatch(/data-tauri-drag-region="deep"/);
  });
});
