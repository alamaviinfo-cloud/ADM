// The words on Chrome's own extensions page, in each language ADM speaks: the browser shows its
// buttons in its own language, so a guide naming them in English sends people looking for words
// that aren't there. Taken from Chrome's language files (IDS "Developer mode", "Load unpacked").

import type { Language } from "./i18n";

interface BrowserLabels {
  developerMode: string;
  loadUnpacked: string;
}

const ENGLISH: BrowserLabels = { developerMode: "Developer mode", loadUnpacked: "Load unpacked" };

const LABELS: Partial<Record<Language, BrowserLabels>> = {
  ar: { developerMode: "وضع مطوّر البرامج", loadUnpacked: "تحميل إضافة تم فك حزمتها" },
  bn: { developerMode: "ডেভেলপার মোড", loadUnpacked: "আনপ্যাক করা অবস্থায় লোড করুন" },
  cs: { developerMode: "Režim pro vývojáře", loadUnpacked: "Načíst rozbalené" },
  de: { developerMode: "Entwicklermodus", loadUnpacked: "Entpackte Erweiterung laden" },
  el: { developerMode: "Λειτουργία για προγραμματιστές", loadUnpacked: "Φόρτωση ανεπτυγμένης επέκτασης" },
  es: { developerMode: "Modo Desarrollador", loadUnpacked: "Cargar descomprimida" },
  fa: { developerMode: "حالت برنامه‌نویس", loadUnpacked: "بار کردن غیرفشرده" },
  fr: { developerMode: "Mode développeur", loadUnpacked: "Charger l'extension non empaquetée" },
  id: { developerMode: "Mode developer", loadUnpacked: "Muat yang belum dibuka" },
  it: { developerMode: "Modalità sviluppatore", loadUnpacked: "Carica estensione non pacchettizzata" },
  ja: { developerMode: "デベロッパー モード", loadUnpacked: "パッケージ化されていない拡張機能を読み込む" },
  pt: { developerMode: "Modo do desenvolvedor", loadUnpacked: "Carregar sem compactação" },
  ru: { developerMode: "Режим разработчика", loadUnpacked: "Загрузить распакованное расширение" },
  tr: { developerMode: "Geliştirici modu", loadUnpacked: "Paketlenmemiş öğe yükle" },
  vi: { developerMode: "Chế độ dành cho nhà phát triển", loadUnpacked: "Tải tiện ích đã giải nén" },
  zh: { developerMode: "开发者模式", loadUnpacked: "加载未打包的扩展程序" },
};

/** The labels in `language`; English where Chrome itself has no such language. */
export function browserLabels(language: Language): BrowserLabels {
  return LABELS[language] ?? ENGLISH;
}
