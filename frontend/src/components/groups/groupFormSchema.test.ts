import { describe, expect, it } from "vitest";
import {
  groupFormResolver,
  groupValuesToInput,
  parseGroupIconSvgInput,
  validateAssetGroupIconSvg,
} from "./groupFormSchema";

describe("groupFormSchema", () => {
  it("空名称拒绝，保存时只规范化表单字段", async () => {
    const values = {
      name: " Review ",
      description: " ",
      color: "#10b981",
      displayIcon: " ",
      iconSvg: null,
      enabled: true,
    };
    const invalidResult = await groupFormResolver(
      { ...values, name: " " },
      undefined,
      { fields: {}, shouldUseNativeValidation: false },
    );
    expect(invalidResult.values).toEqual({});
    expect(invalidResult.errors.name?.message).toBe(
      "group.form.error.nameRequired",
    );

    const validResult = await groupFormResolver(values, undefined, {
      fields: {},
      shouldUseNativeValidation: false,
    });
    expect(validResult.errors).toEqual({});
    expect(
      groupValuesToInput(validResult.values as typeof values),
    ).toMatchObject({
      name: "Review",
      description: null,
      display_icon: null,
      enabled: true,
    });
  });

  it("非十六进制颜色拒绝", async () => {
    const values = {
      name: "Valid Group",
      description: "Desc",
      color: "red",
      displayIcon: "",
      iconSvg: null,
      enabled: true,
    };
    const namedColorResult = await groupFormResolver(values, undefined, {
      fields: {},
      shouldUseNativeValidation: false,
    });
    expect(namedColorResult.values).toEqual({});
    expect(namedColorResult.errors.color?.message).toBe(
      "group.form.error.colorInvalid",
    );

    const invalidHexResult = await groupFormResolver(
      { ...values, color: "#ZZZZZZ" },
      undefined,
      { fields: {}, shouldUseNativeValidation: false },
    );
    expect(invalidHexResult.values).toEqual({});
    expect(invalidHexResult.errors.color?.message).toBe(
      "group.form.error.colorInvalid",
    );

    const validHexResult = await groupFormResolver(
      { ...values, color: "#3b82f6" },
      undefined,
      { fields: {}, shouldUseNativeValidation: false },
    );
    expect(validHexResult.errors).toEqual({});
  });

  it("解析合法的 JSON 和 SVG markup iconSvg", () => {
    const validJson = JSON.stringify({
      paths: [{ d: "M10 10" }],
      view_box: "0 0 20 20",
    });
    expect(parseGroupIconSvgInput(validJson)).toEqual({
      paths: [{ d: "M10 10" }],
      view_box: "0 0 20 20",
    });

    const invalidJson = JSON.stringify({ paths: [] });
    expect(parseGroupIconSvgInput(invalidJson)).toBeNull();

    expect(parseGroupIconSvgInput("")).toBeNull();
  });

  it("拒绝未知字段或非法 clip_rule 的 SVG JSON", () => {
    expect(
      validateAssetGroupIconSvg({
        paths: [{ d: "M10 10" }],
        extra: true,
      }),
    ).toBeNull();

    expect(
      validateAssetGroupIconSvg({
        paths: [{ d: "M10 10", clip_rule: "invalid-rule" }],
      }),
    ).toBeNull();

    expect(
      parseGroupIconSvgInput(
        JSON.stringify({
          paths: [{ d: "M10 10", unknownField: 1 }],
        }),
      ),
    ).toBeNull();
  });
});
