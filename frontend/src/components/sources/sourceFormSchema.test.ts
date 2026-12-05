import { describe, expect, it } from "vitest";
import {
  sourceFormResolver,
  validateSourceFormValues,
} from "./sourceFormSchema";
import type { SourceImportFormValues } from "../../utils/sourceImport";

const valid: SourceImportFormValues = {
  rootPath: "/tmp/skills",
  name: "",
  priority: "10",
  enabled: true,
  includeGlobsText: "",
  excludeGlobsText: "",
};

describe("sourceFormSchema", () => {
  it("空路径和小数priority属于字段错误", async () => {
    const invalidValues = {
      ...valid,
      rootPath: " ",
      priority: "1.5",
    };
    const errors = validateSourceFormValues(invalidValues);
    expect(Object.keys(errors).sort()).toEqual(["priority", "rootPath"]);

    const result = await sourceFormResolver(invalidValues, undefined, {
      fields: {},
      shouldUseNativeValidation: false,
    });
    expect(result.values).toEqual({});
    expect(Object.keys(result.errors).sort()).toEqual(["priority", "rootPath"]);
  });

  it("空priority或整数字符串为合法输入", async () => {
    for (const priority of ["", "0", "-5"]) {
      const candidate = { ...valid, priority };
      expect(validateSourceFormValues(candidate)).toEqual({});
      const result = await sourceFormResolver(candidate, undefined, {
        fields: {},
        shouldUseNativeValidation: false,
      });
      expect(result).toEqual({ values: candidate, errors: {} });
    }
  });

  it("非数字priority判定为错误", async () => {
    const invalidValues = {
      ...valid,
      priority: "abc",
    };
    const errors = validateSourceFormValues(invalidValues);
    expect(Object.keys(errors)).toEqual(["priority"]);

    const result = await sourceFormResolver(invalidValues, undefined, {
      fields: {},
      shouldUseNativeValidation: false,
    });
    expect(result.values).toEqual({});
    expect(Object.keys(result.errors)).toEqual(["priority"]);
  });
});
