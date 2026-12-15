import { describe, expect, it } from "vitest";
import { messages } from "./messages";

function interpolationParams(value: string): string[] {
  return Array.from(
    value.matchAll(/\{\{\s*([\w.]+)\s*\}\}/g),
    (match) => match[1] ?? "",
  ).sort();
}

describe("i18n resource parity", () => {
  const locales = Object.keys(messages) as Array<keyof typeof messages>;
  const [zhLocale, enLocale] = locales;

  it("declares the zh and en locales", () => {
    expect(zhLocale).toBe("zh");
    expect(enLocale).toBe("en");
  });

  it("keeps identical key sets and non-empty translations in zh and en", () => {
    const zh = messages.zh;
    const en = messages.en;
    const zhKeys = Object.keys(zh).sort();
    const enKeys = Object.keys(en).sort();

    expect(zhKeys.filter((key) => !(key in en))).toEqual([]);
    expect(enKeys.filter((key) => !(key in zh))).toEqual([]);

    const missingValues = [...zhKeys, ...enKeys].filter((key) => {
      const zhValue = zh[key as keyof typeof zh];
      const enValue = en[key as keyof typeof en];
      return !zhValue?.trim() || !enValue?.trim();
    });
    expect(missingValues).toEqual([]);
  });

  it("never falls back to the raw translation key in either locale", () => {
    for (const [key, value] of Object.entries(messages.zh)) {
      expect(value, `zh raw fallback for ${key}`).not.toBe(key);
    }
    for (const [key, value] of Object.entries(messages.en)) {
      expect(value, `en raw fallback for ${key}`).not.toBe(key);
    }
  });

  it("matches interpolation params between zh and en for every key", () => {
    const mismatches: string[] = [];
    for (const key of Object.keys(messages.zh)) {
      const zhValue = messages.zh[key as keyof typeof messages.zh];
      const enValue = messages.en[key as keyof typeof messages.en];
      const zhParams = interpolationParams(zhValue);
      const enParams = interpolationParams(enValue);
      if (zhParams.join(",") !== enParams.join(",")) {
        mismatches.push(
          `${key} (zh: ${zhParams.join(",") || "-"}, en: ${enParams.join(",") || "-"})`,
        );
      }
    }
    expect(mismatches).toEqual([]);
  });
});
