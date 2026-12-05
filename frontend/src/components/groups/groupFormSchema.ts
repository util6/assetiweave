import type { FieldErrors, Resolver } from "react-hook-form";
import { isHexColor } from "../../theme/colorValidation";
import type { AssetGroupIconSvg, AssetGroupInput } from "../../types";

export interface GroupFormValues {
  name: string;
  description: string;
  color: string;
  displayIcon: string;
  iconSvg: AssetGroupIconSvg | null;
  enabled: boolean;
}

const ALLOWED_SVG_KEYS = new Set(["paths", "view_box"]);
const ALLOWED_SVG_PATH_KEYS = new Set(["d", "clip_rule", "fill_rule"]);

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function validateAssetGroupIconSvg(
  input: unknown,
): AssetGroupIconSvg | null {
  if (!isPlainRecord(input)) {
    return null;
  }

  for (const key of Object.keys(input)) {
    if (!ALLOWED_SVG_KEYS.has(key)) {
      return null;
    }
  }

  let normalizedViewBox: string | undefined;
  if (input.view_box !== undefined) {
    if (typeof input.view_box !== "string") {
      return null;
    }
    const trimmedViewBox = input.view_box.trim();
    if (trimmedViewBox.length === 0) {
      return null;
    }
    normalizedViewBox = trimmedViewBox;
  }

  if (!Array.isArray(input.paths) || input.paths.length === 0) {
    return null;
  }

  const normalizedPaths: AssetGroupIconSvg["paths"] = [];
  for (const path of input.paths) {
    if (!isPlainRecord(path)) {
      return null;
    }
    for (const key of Object.keys(path)) {
      if (!ALLOWED_SVG_PATH_KEYS.has(key)) {
        return null;
      }
    }
    if (typeof path.d !== "string") {
      return null;
    }
    const trimmedD = path.d.trim();
    if (trimmedD.length === 0) {
      return null;
    }

    let clipRule: "evenodd" | "nonzero" | undefined;
    if (path.clip_rule !== undefined) {
      const normalized = normalizeSvgRule(path.clip_rule);
      if (!normalized) {
        return null;
      }
      clipRule = normalized;
    }

    let fillRule: "evenodd" | "nonzero" | undefined;
    if (path.fill_rule !== undefined) {
      const normalized = normalizeSvgRule(path.fill_rule);
      if (!normalized) {
        return null;
      }
      fillRule = normalized;
    }

    normalizedPaths.push({
      d: trimmedD,
      ...(clipRule !== undefined ? { clip_rule: clipRule } : {}),
      ...(fillRule !== undefined ? { fill_rule: fillRule } : {}),
    });
  }

  return {
    paths: normalizedPaths,
    ...(normalizedViewBox !== undefined ? { view_box: normalizedViewBox } : {}),
  };
}

export function validateGroupFormValues(
  values: GroupFormValues,
): FieldErrors<GroupFormValues> {
  const errors: FieldErrors<GroupFormValues> = {};
  if (values.name.trim().length === 0) {
    errors.name = {
      type: "validate",
      message: "group.form.error.nameRequired",
    };
  }
  if (!isHexColor(values.color.trim())) {
    errors.color = {
      type: "validate",
      message: "group.form.error.colorInvalid",
    };
  }
  if (
    values.iconSvg !== null &&
    validateAssetGroupIconSvg(values.iconSvg) === null
  ) {
    errors.iconSvg = { type: "validate", message: "invalid" };
  }
  return errors;
}

export const groupFormResolver: Resolver<GroupFormValues> = async (values) => {
  const errors = validateGroupFormValues(values);
  if (Object.keys(errors).length > 0) {
    return { values: {}, errors };
  }
  const normalizedIconSvg =
    values.iconSvg !== null ? validateAssetGroupIconSvg(values.iconSvg) : null;
  return {
    values: {
      ...values,
      name: values.name.trim(),
      color: values.color.trim(),
      iconSvg: normalizedIconSvg,
    },
    errors: {},
  };
};

export function groupValuesToInput(values: GroupFormValues): AssetGroupInput {
  const trimmedName = values.name.trim();
  const trimmedDescription = values.description.trim();
  const trimmedDisplayIcon = values.displayIcon.trim();
  const trimmedColor = values.color.trim();

  return {
    name: trimmedName,
    description: trimmedDescription.length > 0 ? trimmedDescription : null,
    color: trimmedColor.length > 0 ? trimmedColor : null,
    display_icon: trimmedDisplayIcon.length > 0 ? trimmedDisplayIcon : null,
    icon_svg: values.iconSvg,
    enabled: values.enabled,
  };
}

export function parseGroupIconSvgInput(
  input: string,
): AssetGroupIconSvg | null {
  const trimmed = input.trim();
  if (!trimmed) {
    return null;
  }

  // 1. 尝试作为 JSON 解析并用纯 TS 校验器校验
  try {
    const parsedJson = JSON.parse(trimmed);
    const validated = validateAssetGroupIconSvg(parsedJson);
    if (validated) {
      return validated;
    }
  } catch {
    // 不是合法 JSON，继续尝试 SVG 标签解析
  }

  // 2. 尝试作为 SVG Markup 解析
  if (trimmed.includes("<svg") && typeof DOMParser !== "undefined") {
    try {
      const document = new DOMParser().parseFromString(
        trimmed,
        "image/svg+xml",
      );
      if (document.querySelector("parsererror")) {
        return null;
      }
      const svg = document.querySelector("svg");
      if (!svg) {
        return null;
      }

      const paths = Array.from(svg.querySelectorAll("path")).flatMap((path) => {
        const d = path.getAttribute("d")?.trim();
        if (!d) return [];
        const clipRule = normalizeSvgRule(
          path.getAttribute("clip-rule") ?? path.getAttribute("clipRule"),
        );
        const fillRule = normalizeSvgRule(
          path.getAttribute("fill-rule") ?? path.getAttribute("fillRule"),
        );
        return [
          {
            d,
            ...(clipRule ? { clip_rule: clipRule } : {}),
            ...(fillRule ? { fill_rule: fillRule } : {}),
          },
        ];
      });
      if (paths.length === 0) {
        return null;
      }

      const viewBox = svg.getAttribute("viewBox")?.trim();
      const candidate = {
        paths,
        ...(viewBox ? { view_box: viewBox } : {}),
      };

      return validateAssetGroupIconSvg(candidate);
    } catch {
      return null;
    }
  }

  return null;
}

function normalizeSvgRule(value: unknown): "evenodd" | "nonzero" | null {
  return value === "evenodd" || value === "nonzero" ? value : null;
}
