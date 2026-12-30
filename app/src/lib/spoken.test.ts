import { describe, expect, it } from "vitest";
import { markWords } from "./spoken";

const marked = (text: string, query: string) => markWords(text, query).filter((p) => p.hit).map((p) => p.text);

describe("markWords", () => {
  it("finds words whatever their case and accents", () => {
    expect(marked("Yeni bütçeyi anlatacağım.", "BUTCE")).toEqual(["bütçe"]);
    expect(marked("IŞIKLARI kapat, ışık yeter", "isik")).toEqual(["IŞIK", "ışık"]);
    expect(marked("İstanbul ofisi", "istanbul")).toEqual(["İstanbul"]);
  });

  it("marks every word of the search and keeps the text whole", () => {
    const parts = markWords("Giderler %10 arttı.", "artt gider");
    expect(parts.map((p) => p.text).join("")).toBe("Giderler %10 arttı.");
    expect(parts.filter((p) => p.hit).map((p) => p.text)).toEqual(["Gider", "artt"]);
    expect(marked("Merhaba", "  ")).toEqual([]);
  });
});
