import { describe, expect, it } from "vitest";
import tailwindConfig from "../../tailwind.config";
import { themeCssVars } from "./cssVars";
import { BADGE_SIZE_MAX_HEIGHT_PX, BADGE_TONE_COLOR_CONTRACT } from "./recipes";
import type { ThemeDefinition, ThemeTokens } from "./schema";
import { normalizeThemeId, themeOptions, themeRegistry } from "./themes";

const themeIds = [
  "promptStudio",
  "midnight",
  "sunlight",
  "violetDark",
  "violetLight",
] as const;

const tokenGroups = [
  "palette",
  "surface",
  "control",
  "navigation",
  "button",
  "switch",
  "status",
  "effect",
  "component",
] satisfies Array<keyof ThemeTokens>;

const requiredCssVars = [
  "--color-background",
  "--color-surface",
  "--color-surface-lowest",
  "--color-surface-low",
  "--color-surface-card",
  "--color-surface-high",
  "--color-surface-highest",
  "--color-border",
  "--color-outline",
  "--color-outline-variant",
  "--color-on-surface",
  "--color-on-surface-variant",
  "--color-primary",
  "--color-primary-strong",
  "--color-status-update",
  "--color-status-create",
  "--color-status-remove",
  "--color-status-conflict",
  "--color-grid-line",
  "--theme-page-glow",
  "--theme-page-sheen",
  "--theme-grid-opacity",
  "--theme-inset-highlight",
  "--theme-panel-shadow",
  "--theme-glow",
  "--theme-focus-ring",
  "--theme-scrim",
  "--theme-glass-opacity",
  "--theme-hover-lift",
  "--theme-card-bg",
  "--theme-card-border",
  "--theme-card-header",
  "--theme-control-bg",
  "--theme-control-hover",
  "--theme-control-border",
  "--theme-control-fg",
  "--theme-button-primary-bg",
  "--theme-button-primary-hover",
  "--theme-button-primary-fg",
  "--theme-nav-bg",
  "--theme-nav-hover",
  "--theme-nav-active",
  "--theme-nav-active-fg",
  "--theme-nav-active-border",
  "--theme-nav-indicator",
  "--theme-subnav-bg",
  "--theme-toolbar-bg",
  "--theme-switch-bg",
  "--theme-switch-thumb",
  "--theme-switch-checked",
  "--theme-switch-checked-thumb",
  "--theme-shadow-card",
  "--theme-shadow-panel",
  "--theme-shadow-toolbar",
  "--theme-shadow-dialog",
  "--theme-shadow-control-inset",
  "--theme-shadow-active",
] as const;

describe("theme registry", () => {
  it("keeps the theme option order stable", () => {
    expect(themeOptions.map((theme) => theme.id)).toEqual([...themeIds]);
  });

  it("normalizes current and legacy stored theme ids", () => {
    expect(normalizeThemeId("promptStudio")).toBe("promptStudio");
    expect(normalizeThemeId("midnight")).toBe("midnight");
    expect(normalizeThemeId("sunlight")).toBe("sunlight");
    expect(normalizeThemeId("violetDark")).toBe("violetDark");
    expect(normalizeThemeId("violetLight")).toBe("violetLight");
    expect(normalizeThemeId("graphite")).toBe("violetDark");
    expect(normalizeThemeId("forest")).toBe("sunlight");
    expect(normalizeThemeId("ember")).toBe("sunlight");
    expect(normalizeThemeId("unknown")).toBe("promptStudio");
  });

  it("registers complete theme definitions", () => {
    for (const themeId of themeIds) {
      const theme = themeRegistry[themeId];

      expect(theme).toMatchObject<Partial<ThemeDefinition>>({
        id: themeId,
        mode: expect.stringMatching(/^(dark|light)$/),
      });
      expect(theme.swatches).toHaveLength(4);

      for (const group of tokenGroups) {
        expect(theme.tokens[group]).toBeDefined();
        expect(Object.keys(theme.tokens[group]).length).toBeGreaterThan(0);
      }
    }
  });

  it("exports every CSS variable used by Tailwind and foundation recipes", () => {
    for (const themeId of themeIds) {
      const vars = themeCssVars(themeRegistry[themeId]);

      for (const variableName of requiredCssVars) {
        expect(vars[variableName], `${themeId} ${variableName}`).toBeTruthy();
      }
    }
  });

  it("restores true pill radius and defines all small font-size tokens", () => {
    const extend = tailwindConfig.theme.extend;
    expect(extend.borderRadius.full).toBe("9999px");

    const requiredSmallTokens = [
      "caption",
      "body-xs",
      "code-xs",
      "code-sm",
      "label-xs",
      "label-sm",
    ] as const;

    for (const token of requiredSmallTokens) {
      const spec = extend.fontSize[token];
      expect(spec, token).toBeDefined();
      const lineHeightPx = Number.parseFloat(spec[1].lineHeight);
      expect(lineHeightPx, `${token} lineHeight`).toBeGreaterThan(0);
    }

    const bodySmLineHeight = Number.parseFloat(
      extend.fontSize["body-sm"][1].lineHeight,
    );
    const bodyMdLineHeight = Number.parseFloat(
      extend.fontSize["body-md"][1].lineHeight,
    );
    const h2LineHeight = Number.parseFloat(extend.fontSize.h2[1].lineHeight);

    expect(BADGE_SIZE_MAX_HEIGHT_PX.xs).toBeLessThanOrEqual(bodySmLineHeight);
    expect(BADGE_SIZE_MAX_HEIGHT_PX.sm).toBeLessThanOrEqual(bodyMdLineHeight);
    expect(BADGE_SIZE_MAX_HEIGHT_PX.md).toBeLessThanOrEqual(h2LineHeight);
    expect(BADGE_SIZE_MAX_HEIGHT_PX.auto).toBeLessThanOrEqual(h2LineHeight);
  });

  it("keeps all 5x6 badge tone combinations readable and visually lighter than primary titles", () => {
    const tones = [
      "neutral",
      "primary",
      "create",
      "update",
      "conflict",
      "remove",
    ] as const;

    for (const themeId of themeIds) {
      const { tokens } = themeRegistry[themeId];
      const cardBg = parseRgbTuple(tokens.surface.cardBg);
      const onSurface = parseRgbTuple(tokens.palette.onSurface);
      const onSurfaceVariant = parseRgbTuple(tokens.palette.onSurfaceVariant);
      const titleLc = Math.abs(apcaLc(onSurface, cardBg));

      for (const tone of tones) {
        const fg =
          tone === "neutral"
            ? onSurfaceVariant
            : blendRgb(
                parseRgbTuple(
                  tone === "primary"
                    ? tokens.palette.primary
                    : tokens.status[tone],
                ),
                onSurface,
                BADGE_TONE_COLOR_CONTRACT.inkMixToneWeight,
              );
        const bg =
          tone === "neutral"
            ? blendRgb(
                onSurface,
                cardBg,
                BADGE_TONE_COLOR_CONTRACT.neutralFillAlpha,
              )
            : blendRgb(
                parseRgbTuple(
                  tone === "primary"
                    ? tokens.palette.primary
                    : tokens.status[tone],
                ),
                cardBg,
                BADGE_TONE_COLOR_CONTRACT.toneFillAlpha,
              );
        const badgeLc = Math.abs(apcaLc(fg, bg));

        expect(badgeLc, `${themeId}/${tone} APCA |Lc|`).toBeGreaterThanOrEqual(
          45,
        );
        expect(badgeLc, `${themeId}/${tone} < title`).toBeLessThan(titleLc);
      }
    }
  });
});

function parseRgbTuple(raw: string): [number, number, number] {
  const [r, g, b] = raw.trim().split(/\s+/).map(Number);
  return [r, g, b];
}

function blendRgb(
  fg: [number, number, number],
  bg: [number, number, number],
  alpha: number,
): [number, number, number] {
  return [
    fg[0] * alpha + bg[0] * (1 - alpha),
    fg[1] * alpha + bg[1] * (1 - alpha),
    fg[2] * alpha + bg[2] * (1 - alpha),
  ];
}

function apcaLc(
  txtRgb: [number, number, number],
  bgRgb: [number, number, number],
): number {
  const luminance = (rgb: [number, number, number]) =>
    (rgb[0] / 255) ** 2.4 * 0.2126729 +
    (rgb[1] / 255) ** 2.4 * 0.7151522 +
    (rgb[2] / 255) ** 2.4 * 0.072175;
  let yt = luminance(txtRgb);
  let yb = luminance(bgRgb);
  if (yt < 0.022) yt += (0.022 - yt) ** 1.414;
  if (yb < 0.022) yb += (0.022 - yb) ** 1.414;
  if (Math.abs(yb - yt) < 0.0005) return 0;
  if (yb > yt) {
    const sapc = (yb ** 0.56 - yt ** 0.57) * 1.14;
    return sapc < 0.1 ? 0 : (sapc - 0.027) * 100;
  }
  const sapc = (yb ** 0.65 - yt ** 0.62) * 1.14;
  return sapc > -0.1 ? 0 : (sapc + 0.027) * 100;
}
